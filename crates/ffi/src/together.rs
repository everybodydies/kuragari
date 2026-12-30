//! Watch Together, Jellyfin's SyncPlay groups: [`kuragari_core::together`]
//! for the iPhone's player.
//!
//! While the group's title plays here, play, pause and seek go to the server
//! instead of the player, and come back as [`GroupAct`]s for everyone at the
//! same moment.

use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use jellyfin::syncplay::{Command, GroupInfo, GroupState, GroupUpdate, PlayQueue};
use jellyfin::{Client, ItemKind, SocketMessage, secs_to_ticks, ticks_to_secs};
use kuragari_core::marking::is_special;
use kuragari_core::play::{playable, resume_position};
use kuragari_core::together::line::{self, Host, Line};
use kuragari_core::together::{self as core, Act, Commanded, Ended, Group, Look, Order, Queued};
use tokio::sync::oneshot;

use crate::{Error, Inner, Kuragari, Result};

/// How long the server gets to say whether this app is in the group.
const JOIN_WAIT: Duration = Duration::from_secs(10);
const LOST: &str = "The connection to the group was lost";

/// A group someone on the server has made.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WatchGroup {
    pub id: String,
    pub name: String,
    /// "ada, kim".
    pub members: String,
    /// "Playing".
    pub status: String,
    pub state: WatchState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WatchState {
    Playing,
    Paused,
    Waiting,
    /// Nothing is picked to watch.
    Idle,
}

impl From<GroupState> for WatchState {
    fn from(state: GroupState) -> Self {
        match state {
            GroupState::Playing => Self::Playing,
            GroupState::Paused => Self::Paused,
            GroupState::Waiting => Self::Waiting,
            _ => Self::Idle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GroupMember {
    /// "ada (you)".
    pub name: String,
    pub initials: String,
}

/// The group this app is in.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Together {
    pub id: String,
    pub name: String,
    /// "Waiting for everyone…".
    pub status: String,
    pub state: WatchState,
    pub members: Vec<GroupMember>,
    /// "Meridian · S2 · E5 · Low Water", empty for nothing.
    pub now_playing: String,
    /// The same without the name of an episode that isn't started: Hide
    /// spoilers.
    pub safe_now_playing: String,
    /// The player has the group's title.
    pub plays_here: bool,
    /// The group is on a title that the player doesn't have.
    pub can_watch: bool,
    /// The player has it, but the group goes on without it for now.
    pub is_out: bool,
}

/// What the player has to do.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum GroupAct {
    /// Exactly there.
    Seek { seconds: f64 },
    /// The same, as someone in the group jumped there.
    Jump { seconds: f64 },
    Play,
    Pause,
    Rate { rate: f64 },
}

impl From<Act> for GroupAct {
    fn from(act: Act) -> Self {
        match act {
            Act::Seek(seconds) => Self::Seek { seconds: seconds.max(0.0) },
            Act::Jump(seconds) => Self::Jump { seconds: seconds.max(0.0) },
            Act::Pause(true) => Self::Pause,
            Act::Pause(false) => Self::Play,
            Act::Speed(rate) => Self::Rate { rate },
        }
    }
}

/// The app's side of a group. Called on any thread, one call at a time. A call
/// has to return at once, without calling [`Kuragari`].
#[uniffi::export(with_foreign)]
pub trait TogetherListener: Send + Sync {
    /// `None`: in no group.
    fn changed(&self, group: Option<Together>);
    /// Something to say for a moment. `info`: it only tells something, nothing
    /// was done.
    fn said(&self, message: String, error: bool, info: bool);
    /// Open `id` with [`Kuragari::play_at`], paused at `seconds`, and call
    /// [`Kuragari::group_file_loaded`] when it is there.
    fn play(&self, id: String, seconds: f64);
    /// Something was watched or marked on another device, or may have been
    /// while the app was away: pages load again.
    fn changed_elsewhere(&self);
    /// The group is done with what the player has.
    fn stop(&self);
    /// Have the player do this, if there is one, and call
    /// [`Kuragari::group_acted`].
    fn act(&self, acts: Vec<GroupAct>);
}

#[derive(Default)]
pub(crate) struct Desk {
    listener: Option<Arc<dyn TogetherListener>>,
    group: Option<Group>,
    /// How many groups this app was in.
    groups: u64,
    /// The group joined next was made here.
    creating: bool,
    /// The connection was lost, and the group is being joined again.
    rejoining: bool,
    /// Waits to hear whether this app is in the group it asked for.
    joining: Option<oneshot::Sender<Result<()>>>,
    /// The group's title, and the same without spoilers.
    now_playing: [String; 2],
    /// How often the app was told to act and hasn't said that it did.
    owed: u32,
    /// Where the player said it is, and when.
    seen: Option<(Look, Instant)>,
    /// As last told.
    told: Option<Together>,
}

impl Desk {
    fn said(&self, message: impl Into<String>, error: bool) {
        if let Some(l) = &self.listener {
            l.said(message.into(), error, false);
        }
    }

    /// As [`Desk::said`], for what only tells something.
    fn told(&self, message: impl Into<String>) {
        if let Some(l) = &self.listener {
            l.said(message.into(), false, true);
        }
    }

    /// Tells the app about the group, if anything is new.
    fn tell(&mut self, you: &str) {
        let shown = self.group.as_ref().map(|g| Together {
            id: g.id().into(),
            name: g.name().into(),
            status: core::state_label(g.state(), true).into(),
            state: g.state().into(),
            members: g.members(you).into_iter().map(|(name, initials)| GroupMember { name, initials }).collect(),
            now_playing: self.now_playing[0].clone(),
            safe_now_playing: self.now_playing[1].clone(),
            plays_here: g.plays_here(),
            can_watch: g.can_watch(),
            is_out: g.is_out(),
        });
        if shown == self.told {
            return;
        }
        self.told = shown.clone();
        if let Some(l) = &self.listener {
            l.changed(shown);
        }
    }

    /// Where the player is by now.
    fn position(&self) -> Option<f64> {
        let (look, at) = self.seen.as_ref()?;
        let moves = !(look.paused || look.buffering || look.seeking);
        Some(look.position + if moves { at.elapsed().as_secs_f64() } else { 0.0 })
    }

    /// Notes what the player will do, as it only says so a little later.
    fn does(&mut self, acts: Vec<Act>) -> Vec<GroupAct> {
        let position = self.position();
        if let (Some((look, at)), Some(position)) = (&mut self.seen, position) {
            look.position = position;
            *at = Instant::now();
            for act in &acts {
                match act {
                    Act::Seek(to) | Act::Jump(to) => look.position = to.max(0.0),
                    Act::Pause(pause) => look.paused = *pause,
                    Act::Speed(_) => {}
                }
            }
        }
        acts.into_iter().map(GroupAct::from).collect()
    }

    fn act(&mut self, acts: Vec<Act>) {
        let acts = self.does(acts);
        if let Some(l) = self.listener.as_ref().filter(|_| !acts.is_empty()) {
            self.owed += 1;
            l.act(acts);
        }
    }

    fn joined(&mut self, answer: Result<()>) {
        if let Some(waits) = self.joining.take() {
            let _ = waits.send(answer);
        }
    }
}

#[uniffi::export]
impl Kuragari {
    /// Call it once, before anything else here.
    pub fn start_together(&self, listener: Arc<dyn TogetherListener>) {
        self.inner.together().listener = Some(listener);
        self.inner.listen();
    }

    /// The groups that can be joined.
    pub async fn watch_groups(&self) -> Result<Vec<WatchGroup>> {
        let inner = self.inner.clone();
        self.run(async move {
            let client = inner.client()?;
            match client.syncplay_groups().await {
                Ok(groups) => Ok(groups.iter().map(WatchGroup::from).collect()),
                Err(e) => Err(inner.group_error(&client, "Couldn't list groups", &e).await),
            }
        })
        .await
    }

    /// Makes a group and joins it. Without a `name` it gets the user's. What
    /// plays already starts in it: `playing` at `seconds`.
    pub async fn create_group(&self, name: String, playing: Option<String>, seconds: f64) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move {
            const WHAT: &str = "Couldn't create the group";
            let client = inner.client()?;
            let name = match name.trim() {
                "" => core::default_name(&inner.you()),
                name => name.to_owned(),
            };
            let joined = inner.about_to_join(true);
            let made = async {
                line::connect(&inner).await?;
                client.syncplay_create(&name).await
            };
            match made.await {
                // An older server only says so over the websocket.
                Ok(None) => {}
                Ok(Some(info)) => inner.joined(info),
                Err(e) => return Err(inner.group_error(&client, WHAT, &e).await),
            }
            inner.is_joined(joined, WHAT).await?;
            if let Some(id) = playing
                && let Err(e) = client.syncplay_set_queue(&[id], 0, secs_to_ticks(seconds)).await
            {
                log::warn!("syncplay: couldn't share what's playing: {e}");
                return Err(inner.group_error(&client, "Couldn't start it for the group", &e).await);
            }
            Ok(())
        })
        .await
    }

    pub async fn join_group(&self, id: String) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move {
            const WHAT: &str = "Couldn't join the group";
            let client = inner.client()?;
            let joined = inner.about_to_join(false);
            let asked = async {
                line::connect(&inner).await?;
                client.syncplay_join(&id).await
            };
            if let Err(e) = asked.await {
                return Err(inner.group_error(&client, WHAT, &e).await);
            }
            inner.is_joined(joined, WHAT).await
        })
        .await
    }

    pub async fn leave_group(&self) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move {
            let client = inner.client()?;
            if let Err(e) = client.syncplay_leave().await {
                // Already out on the server's side is fine.
                log::info!("syncplay leave: {e}");
            }
            inner.left(None);
            Ok(())
        })
        .await
    }

    /// Plays `id` for the group, and what follows it. `from_start`: not from
    /// this user's resume point.
    pub async fn play_for_group(&self, id: String, from_start: bool) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move {
            let client = inner.client()?;
            let queued = async {
                let item = client.item(&id).await?;
                let next = match item.kind {
                    ItemKind::Series => inner.rewatched_next(&client, &item.id).await,
                    _ => None,
                };
                let item = playable(&client, item, next, |i| inner.show_kept_marks([i])).await?;
                let rewind = inner.player_settings().rewind_on_resume;
                let start = if from_start { 0.0 } else { resume_position(ticks_to_secs(item.resume_position_ticks()), rewind) };
                let again = match &item.series_id {
                    Some(series) if is_special(&item) => inner.rewatched_next(&client, series).await,
                    _ => None,
                };
                let ids = core::queue_from(&client, &item, |i| inner.with_unsent(i), again).await;
                client.syncplay_set_queue(&ids, 0, secs_to_ticks(start)).await
            };
            match queued.await {
                Ok(()) => Ok(()),
                Err(e) => Err(inner.group_error(&client, "Couldn't start it for the group", &e).await),
            }
        })
        .await
    }

    /// Opens what the group is on, after the player was closed.
    pub fn watch_group(&self) {
        let mut desk = self.inner.together();
        let now = self.inner.line.now();
        let Some(queued) = desk.group.as_mut().map(|g| g.watch(&now)) else { return };
        self.inner.queued(&mut desk, queued);
        desk.tell(&self.inner.you());
    }

    /// Play or pause for everyone. `paused`: the player.
    pub fn toggle_group(&self, paused: bool) {
        let pause = self.inner.together().group.as_ref().map(|g| if g.is_out() { !paused } else { g.toggles_to_pause(paused) });
        if let Some(pause) = pause {
            self.pause_group(pause);
        }
    }

    /// Pause or play for everyone. After [`step_out`](Self::step_out), playing
    /// comes back to the group instead.
    pub fn pause_group(&self, pause: bool) {
        let out = self.inner.together().group.as_ref().is_some_and(Group::is_out);
        if out {
            if !pause {
                self.step_in();
            }
            return;
        }
        self.inner.ask_group("pause/unpause", move |client| async move {
            if pause { client.syncplay_pause().await } else { client.syncplay_unpause().await }
        });
    }

    /// Whether a pause now is someone's doing: the group also pauses while it
    /// waits for a member.
    pub fn group_paused_by_hand(&self) -> bool {
        self.inner.together().group.as_ref().is_some_and(Group::paused_by_hand)
    }

    pub fn seek_group(&self, seconds: f64) {
        self.inner.ask_group("seek", move |client| async move { client.syncplay_seek(secs_to_ticks(seconds)).await });
    }

    /// Whether the group has `id` open in this player: it may have moved on, or
    /// the player been closed, since [`TogetherListener::play`].
    pub fn group_plays(&self, id: String) -> bool {
        self.inner.together().group.as_ref().is_some_and(|g| g.plays_here() && g.item() == Some(id.as_str()))
    }

    /// The player does what [`TogetherListener::act`] said.
    pub fn group_acted(&self) {
        let mut desk = self.inner.together();
        desk.owed = desk.owed.saturating_sub(1);
    }

    /// The player has loaded what [`TogetherListener::play`] asked for.
    pub fn group_file_loaded(&self) {
        if let Some(group) = &mut self.inner.together().group {
            group.file_loaded();
        }
    }

    /// Where the player is. Call it about four times a second while the
    /// group's title is in it. Returns what it has to do to stay in step.
    pub fn group_tick(&self, position: f64, paused: bool, buffering: bool, seeking: bool) -> Vec<GroupAct> {
        let look = Look { position, paused, buffering, seeking };
        let mut desk = self.inner.together();
        // Where it was before a seek that it hasn't heard of.
        if desk.owed > 0 {
            return Vec::new();
        }
        desk.seen = Some((look, Instant::now()));
        let now = self.inner.line.now();
        let Some(step) = desk.group.as_mut().map(|g| g.tick(look, &now)) else { return Vec::new() };
        let acts = desk.does(step.act.into_iter().collect());
        drop(desk);
        if let (Some(report), Ok(client)) = (step.report, self.inner.client()) {
            line::report(&*self.inner, client, report);
        }
        acts
    }

    /// The video is at its end. Returns whether the group goes on with
    /// another, which comes by [`TogetherListener::play`].
    pub fn group_file_ended(&self) -> bool {
        let ended = {
            let mut desk = self.inner.together();
            let ended = desk.group.as_mut().map_or(Ended::Over, Group::file_ended);
            desk.tell(&self.inner.you());
            ended
        };
        let goes_on = ended != Ended::Over;
        if let Ended::AskNext(entry) = ended {
            self.inner.ask_group("next", move |client| async move { client.syncplay_next(&entry).await });
        }
        goes_on
    }

    /// The player is closed, or couldn't play it (`failed`): the group goes on
    /// without waiting for it. Playing something for the group rejoins.
    pub fn group_player_closed(&self, failed: bool) {
        let mut desk = self.inner.together();
        if desk.group.as_mut().map(Group::stop_here) != Some(true) {
            return;
        }
        desk.seen = None;
        if failed {
            desk.told("The group goes on without you. Play something for the group to rejoin.");
        }
        desk.tell(&self.inner.you());
        drop(desk);
        self.inner.ignored(true);
    }

    /// The user is away from the player, which pauses only here.
    pub fn step_out(&self) {
        let mut desk = self.inner.together();
        if desk.group.as_mut().map(Group::step_out) != Some(true) {
            return;
        }
        desk.tell(&self.inner.you());
        drop(desk);
        self.inner.ignored(true);
    }

    /// And back again: the group catches this player up.
    pub fn step_in(&self) {
        let now = self.inner.line.now();
        let mut desk = self.inner.together();
        let Some(queued) = desk.group.as_mut().and_then(|g| g.step_in(&now)) else { return };
        let news = queued != Queued::Nothing;
        self.inner.queued(&mut desk, queued);
        desk.tell(&self.inner.you());
        drop(desk);
        if !news {
            self.inner.ignored(false);
        }
    }

    /// The app is in front again: it may have slept, and the server have given
    /// up on it.
    pub fn resume_together(&self) {
        self.inner.line.woke();
    }
}

impl From<&GroupInfo> for WatchGroup {
    fn from(g: &GroupInfo) -> Self {
        Self {
            id: g.group_id.clone(),
            name: g.group_name.clone(),
            members: core::unique(&g.participants).join(", "),
            status: core::state_label(g.state, false).into(),
            state: g.state.into(),
        }
    }
}

impl Inner {
    fn together(&self) -> MutexGuard<'_, Desk> {
        self.together.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hears what the user does on other devices, once someone is signed in and
    /// there is an app to tell.
    pub(crate) fn listen(self: &Arc<Self>) {
        if self.together().listener.is_some() {
            line::keep(self);
        }
    }

    /// The signed-in user's name.
    fn you(&self) -> String {
        self.session().client.as_ref().and_then(|c| Some(c.session()?.user_name)).unwrap_or_default()
    }

    async fn group_error(self: &Arc<Self>, client: &Client, what: &str, e: &jellyfin::Error) -> Error {
        log::warn!("syncplay: {what}: {e}");
        if matches!(e, jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn) {
            return self.failed(client, e).await;
        }
        let message = core::error_text(what, e, &self.session().server_name);
        Error::Failed { message, offline: e.is_away(), again: None }
    }

    /// Asks the server for something for everyone, while the group's title
    /// plays here.
    fn ask_group<F>(&self, what: &'static str, ask: impl FnOnce(Client) -> F)
    where
        F: Future<Output = jellyfin::Result<()>> + Send + 'static,
    {
        let plays = self.together().group.as_ref().is_some_and(|g| g.plays_here() && !g.is_out());
        if plays && let Ok(client) = self.client() {
            line::send(self, what, ask(client));
        }
    }

    fn ignored(&self, ignore: bool) {
        if let Ok(client) = self.client() {
            line::ignore_wait(self, client, ignore);
        }
    }

    fn about_to_join(&self, creating: bool) -> oneshot::Receiver<Result<()>> {
        let (tx, rx) = oneshot::channel();
        let mut desk = self.together();
        desk.creating = creating;
        desk.joining = Some(tx);
        rx
    }

    async fn is_joined(&self, joined: oneshot::Receiver<Result<()>>, what: &str) -> Result<()> {
        match tokio::time::timeout(JOIN_WAIT, joined).await {
            Ok(Ok(answer)) => answer,
            // Another was asked for meanwhile.
            Ok(Err(_)) => Err(Error::Cancelled),
            Err(_) => Err(Error::failed(format!("{what}: the server didn't answer."))),
        }
    }

    fn joined(self: &Arc<Self>, info: GroupInfo) {
        let mut desk = self.together();
        let again = std::mem::take(&mut desk.rejoining);
        desk.joined(Ok(()));
        if let Some(group) = desk.group.as_mut().filter(|g| g.id() == info.group_id) {
            let unasked = group.joined_again(info, again);
            desk.tell(&self.you());
            drop(desk);
            if unasked {
                self.ignored(true);
            }
            return;
        }
        let name = info.group_name.clone();
        let created = std::mem::take(&mut desk.creating);
        desk.groups += 1;
        desk.group = Some(Group::new(info, desk.groups));
        desk.now_playing = Default::default();
        desk.said(if created { format!("Created {name}") } else { format!("Joined {name}") }, false);
        desk.tell(&self.you());
        drop(desk);
        line::start_clock(self);
    }

    /// `why`: when it isn't the user's doing.
    fn left(&self, why: Option<&str>) {
        self.line.stop_clock();
        let mut desk = self.together();
        desk.rejoining = false;
        desk.seen = None;
        if desk.group.take().is_none() {
            return;
        }
        desk.now_playing = Default::default();
        match why {
            Some(why) => desk.said(why, true),
            None => desk.told("You left the group"),
        }
        desk.tell(&self.you());
    }

    /// The session is over, and the group with it. Nobody needs to hear of it.
    pub(crate) fn end_group(&self) {
        self.line.stop_clock();
        let mut desk = self.together();
        desk.joined(Err(Error::SignedOut));
        desk.group = None;
        desk.rejoining = false;
        desk.seen = None;
        desk.now_playing = Default::default();
        desk.tell("");
    }

    /// Reads who is in the group, after someone joined or left.
    fn refresh_members(self: &Arc<Self>) {
        let Some(id) = self.together().group.as_ref().map(|g| g.id().to_owned()) else { return };
        let Ok(client) = self.client() else { return };
        let inner = self.clone();
        self.rt.spawn(async move {
            match client.syncplay_group(&id).await {
                Ok(info) => {
                    let mut desk = inner.together();
                    if let Some(group) = desk.group.as_mut().filter(|g| g.id() == info.group_id) {
                        group.set_members(info.participants);
                    }
                    desk.tell(&inner.you());
                }
                Err(e) => log::debug!("syncplay group info: {e}"),
            }
        });
    }

    fn on_update(self: &Arc<Self>, update: GroupUpdate) {
        log::debug!("syncplay update: {update:?}");
        match update {
            GroupUpdate::GroupJoined(info) => self.joined(info),
            // Something asked before the group was joined again.
            GroupUpdate::NotInGroup if self.together().rejoining => {}
            GroupUpdate::GroupLeft(_) | GroupUpdate::NotInGroup => self.left(None),
            GroupUpdate::GroupDoesNotExist => {
                const GONE: &str = "That group no longer exists.";
                self.together().joined(Err(Error::failed(GONE)));
                let mut desk = self.together();
                let rejoining = std::mem::take(&mut desk.rejoining);
                drop(desk);
                if rejoining {
                    self.left(Some("The group no longer exists"));
                }
            }
            GroupUpdate::LibraryAccessDenied => {
                const DENIED: &str = "You don't have access to what the group is playing";
                let mut desk = self.together();
                if desk.rejoining {
                    drop(desk);
                    self.left(Some(DENIED));
                } else if desk.joining.is_some() {
                    desk.joined(Err(Error::failed(format!("{DENIED}."))));
                } else {
                    desk.said(DENIED, true);
                }
            }
            GroupUpdate::UserJoined(name) => {
                self.together().told(format!("{name} joined the group"));
                self.refresh_members();
            }
            GroupUpdate::UserLeft(name) => {
                self.together().told(format!("{name} left the group"));
                self.refresh_members();
            }
            GroupUpdate::StateUpdate { state, .. } => {
                let mut desk = self.together();
                if let Some(group) = &mut desk.group {
                    group.set_state(state, &self.line.now());
                }
                desk.tell(&self.you());
            }
            GroupUpdate::PlayQueue(queue) => self.on_queue(queue),
            GroupUpdate::Other(what) => log::info!("syncplay: unhandled group update: {what}"),
            _ => {}
        }
    }

    fn on_queue(self: &Arc<Self>, queue: PlayQueue) {
        let mut desk = self.together();
        let now = self.line.now();
        let Some(group) = &mut desk.group else { return };
        let before = group.item().map(str::to_owned);
        let queued = group.on_queue(queue, &now);
        let item = group.item().map(str::to_owned);
        if item != before {
            desk.now_playing = Default::default();
            if let Some(item) = item {
                self.name_playing(item);
            }
        }
        self.queued(&mut desk, queued);
        desk.tell(&self.you());
    }

    fn queued(&self, desk: &mut Desk, queued: Queued) {
        let Some(listener) = desk.listener.clone() else { return };
        match queued {
            Queued::Nothing => {}
            Queued::Stop => {
                desk.seen = None;
                listener.stop();
            }
            Queued::Play { item, at, report } => {
                desk.seen = None;
                if let Ok(client) = self.client() {
                    line::report(self, client, report);
                }
                listener.play(item, at);
            }
        }
    }

    /// Looks up the title of what the group is on.
    fn name_playing(self: &Arc<Self>, id: String) {
        let Ok(client) = self.client() else { return };
        let inner = self.clone();
        self.rt.spawn(async move {
            match client.item(&id).await {
                Ok(item) => {
                    let mut desk = inner.together();
                    if desk.group.as_ref().and_then(Group::item) == Some(id.as_str()) {
                        desk.now_playing = [core::title_of(&item), core::safe_title_of(&item)];
                        desk.tell(&inner.you());
                    }
                }
                Err(e) => log::debug!("syncplay: the group's title: {e}"),
            }
        });
    }

    fn on_command(self: &Arc<Self>, command: Command) {
        log::debug!("syncplay command: {command:?}");
        let mut desk = self.together();
        let (at, now) = (desk.position(), self.line.now());
        let Some(commanded) = desk.group.as_mut().map(|g| g.on_command(&command, at, &now)) else { return };
        match commanded {
            Commanded::Nothing => {}
            Commanded::Stop => self.queued(&mut desk, Queued::Stop),
            Commanded::Do { acts, later } => {
                desk.act(acts);
                if let Some(order) = later {
                    let (inner, wait) = (self.clone(), order.delay(&now));
                    self.rt.spawn(async move {
                        tokio::time::sleep(wait).await;
                        inner.due(&order);
                    });
                }
            }
        }
        desk.tell(&self.you());
    }

    fn due(&self, order: &Order) {
        let mut desk = self.together();
        let (at, now) = (desk.position(), self.line.now());
        let acts = desk.group.as_mut().map(|g| g.due(order, at, &now)).unwrap_or_default();
        desk.act(acts);
    }
}

impl Host for Inner {
    fn rt(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    fn line(&self) -> &Line {
        &self.line
    }

    fn client(&self) -> Option<Client> {
        Inner::client(self).ok()
    }

    fn heard(self: &Arc<Self>, message: SocketMessage) {
        match message {
            SocketMessage::SyncPlayGroupUpdate(update) => self.on_update(update),
            SocketMessage::SyncPlayCommand(command) => self.on_command(command),
            SocketMessage::Other { kind, .. } if kind.starts_with("SyncPlay") => {
                log::warn!("syncplay: couldn't read a {kind} message from the server");
            }
            _ => {}
        }
    }

    fn changed_elsewhere(self: &Arc<Self>) {
        // The downloads' own places and marks too.
        if let Some(desk) = self.downloads.get() {
            desk.shelf.ask_shows();
        }
        if let Some(l) = &self.together().listener {
            l.changed_elsewhere();
        }
    }

    fn reconnected(self: &Arc<Self>) {
        let id = {
            let mut desk = self.together();
            let Some(id) = desk.group.as_ref().map(|g| g.id().to_owned()) else { return };
            desk.rejoining = true;
            id
        };
        let Ok(client) = Inner::client(self) else { return };
        let inner = self.clone();
        self.rt.spawn(async move {
            let asked = client.syncplay_join(&id).await;
            if let Err(e) = &asked {
                log::warn!("syncplay join again: {e}");
            } else {
                tokio::time::sleep(JOIN_WAIT).await;
            }
            // Refused, or no answer came.
            if inner.together().rejoining {
                inner.left(Some(LOST));
            }
        });
    }

    fn signed_out(self: &Arc<Self>) {
        self.end_group();
    }
}
