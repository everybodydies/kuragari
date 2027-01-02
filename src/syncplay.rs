//! Watch Together: Jellyfin SyncPlay groups.
//!
//! What a group makes the player do, and what the server hears of it, is in
//! [`kuragari_core::together`], shared with the iPhone app. Here are the sheet
//! and mpv: while in a group the user's play / pause / seek goes to the server
//! instead of mpv (the player asks [`request_toggle_pause`] etc. first).
//!
//! Group state lives on the UI thread (like the player); the socket,
//! clock sync and requests run on tokio.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;

use jellyfin::syncplay::{Command, GroupInfo, GroupUpdate, PlayQueue};
use jellyfin::{ItemKind, SocketMessage, secs_to_ticks, ticks_to_secs};
use kuragari_core::together::line::{self, Line};
use kuragari_core::together::{self, Act, Commanded, Ended, Group, Look, Order, Queued};
use libmpv2::Mpv;
use slint::{ComponentHandle, SharedString};

use crate::app::{App, AppRef, Route, model};
use crate::{AppState, AppWindow, SyncGroup, SyncPlay};

static LINE: LazyLock<Line> = LazyLock::new(Line::default);

thread_local! {
    static GROUP: RefCell<Option<Group>> = const { RefCell::new(None) };
    /// How many groups this app was in.
    static GROUPS: Cell<u64> = const { Cell::new(0) };
    /// The connection was lost: the group joined next may be the same one.
    static RECONNECTED: Cell<bool> = const { Cell::new(false) };
}

impl line::Host for App {
    fn rt(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    fn line(&self) -> &Line {
        &LINE
    }

    fn client(&self) -> Option<jellyfin::Client> {
        self.jf()
    }

    fn heard(self: &Arc<Self>, message: SocketMessage) {
        let app = self.clone();
        self.on_ui(move |w| on_message(&app, w, message));
    }

    fn changed_elsewhere(self: &Arc<Self>) {
        crate::library::changed_elsewhere(self);
    }

    fn reconnected(self: &Arc<Self>) {
        let app = self.clone();
        self.on_ui(move |_| {
            let (Some(client), Some(id)) = (app.jf(), with_group(|g| g.id().to_owned())) else { return };
            RECONNECTED.set(true);
            let app2 = app.clone();
            app.spawn(async move { client.syncplay_join(&id).await }, move |w, result| {
                if let Err(e) = result {
                    log::warn!("syncplay join again: {e}");
                    left(&app2, w, Some("The connection to the group was lost"));
                }
            });
        });
    }

    fn signed_out(self: &Arc<Self>) {
        let app = self.clone();
        self.on_ui(move |w| left(&app, w, None));
    }
}

fn with_group<R>(f: impl FnOnce(&mut Group) -> R) -> Option<R> {
    GROUP.with(|g| g.borrow_mut().as_mut().map(f))
}

/// True while in a Watch Together group.
pub fn active() -> bool {
    GROUP.with(|g| g.borrow().is_some())
}

// ===========================================================================
// Setup and the sheet's callbacks
// ===========================================================================

/// For player code that has no `AppRef` at hand (segment skips).
static APP: OnceLock<AppRef> = OnceLock::new();

/// Someone signed in: hears from now on what they do on other devices.
pub fn listen(app: &AppRef) {
    line::keep(app);
}

/// Closes the connection to the server and makes another.
pub fn connect_anew() {
    LINE.connect_anew();
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let _ = APP.set(app.clone());
    let sp = w.global::<SyncPlay>();
    {
        let app = app.clone();
        sp.on_open_sheet(move || {
            if let Some(w) = app.ui.upgrade() {
                let sp = w.global::<SyncPlay>();
                clear_error(&sp);
                show_can_watch(&w);
                sp.set_sheet_open(true);
                if !active() {
                    refresh_groups(&app);
                }
            }
        });
    }
    {
        let app = app.clone();
        sp.on_refresh(move || refresh_groups(&app));
    }
    {
        let app = app.clone();
        sp.on_create(move |name| create(&app, name.trim().to_string()));
    }
    {
        let app = app.clone();
        sp.on_join(move |id| join(&app, id.to_string()));
    }
    {
        let app = app.clone();
        sp.on_leave(move || leave(&app));
    }
    {
        let app = app.clone();
        sp.on_watch(move || {
            let Some(w) = app.ui.upgrade() else { return };
            w.global::<SyncPlay>().set_sheet_open(false);
            if let Some(queued) = with_group(|g| g.watch(&LINE.now())) {
                do_queued(&app, &w, queued);
            }
        });
    }
    {
        let app = app.clone();
        sp.on_retry(move || {
            let last = LAST_TRY.lock().ok().and_then(|l| l.clone());
            match last {
                Some(Try::List) => refresh_groups(&app),
                Some(Try::Create(name)) => create(&app, name),
                Some(Try::Join(id)) => join(&app, id),
                None => {}
            }
        });
    }
    {
        // The session ended: close the sheet and go to sign-in.
        let app = app.clone();
        sp.on_sign_in(move || {
            if let Some(w) = app.ui.upgrade() {
                w.global::<SyncPlay>().set_sheet_open(false);
                crate::library::report(&app, &w, "", &jellyfin::Error::Unauthorized);
            }
        });
    }
}

/// The last list, create or join, for the error's Try again.
#[derive(Clone)]
enum Try {
    List,
    Create(String),
    Join(String),
}
thread_local! {
    /// A group is being made here: the one joined next is new.
    static CREATING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
static LAST_TRY: Mutex<Option<Try>> = Mutex::new(None);

fn remember(t: Try) {
    if let Ok(mut l) = LAST_TRY.lock() {
        *l = Some(t);
    }
}

/// `target`: what runs ("create", "leave", or the group id being joined),
/// so the spinner sits on that button; "" when nothing runs.
fn set_busy(w: &AppWindow, target: &str) {
    let sp = w.global::<SyncPlay>();
    sp.set_busy(!target.is_empty());
    sp.set_busy_target(target.into());
}

/// Shows a failed list, create or join in the sheet, in plain words, with
/// Try again. The raw error goes to the log.
/// An ended session offers Sign in instead.
fn show_error(w: &AppWindow, what: &str, e: &jellyfin::Error) {
    log::warn!("syncplay: {what}: {e}");
    let sp = w.global::<SyncPlay>();
    let server = w.global::<AppState>().get_server_name();
    let signed_out = matches!(e, jellyfin::Error::Unauthorized | jellyfin::Error::NotSignedIn);
    sp.set_error(together::error_text(what, e, &server).into());
    sp.set_can_retry(!signed_out && !matches!(e, jellyfin::Error::Forbidden(_)));
    sp.set_needs_sign_in(signed_out);
}

/// Clears the error row (and a failed list with it).
fn clear_error(sp: &SyncPlay) {
    sp.set_error("".into());
    sp.set_can_retry(false);
    sp.set_needs_sign_in(false);
    sp.set_list_failed(false);
}

fn refresh_groups(app: &AppRef) {
    let Some(client) = app.jf() else { return };
    remember(Try::List);
    app.on_ui(|w| {
        let sp = w.global::<SyncPlay>();
        // A new look replaces a failed one; other errors stay.
        if sp.get_list_failed() {
            clear_error(&sp);
        }
        sp.set_loading(true);
    });
    app.spawn(async move { client.syncplay_groups().await }, |w, result| {
        let sp = w.global::<SyncPlay>();
        sp.set_loading(false);
        match result {
            Ok(groups) => {
                clear_error(&sp);
                sp.set_groups(model(groups.iter().map(group_row).collect()));
            }
            Err(e) => {
                sp.set_groups(model(Vec::new()));
                show_error(w, "Couldn't list groups", &e);
                sp.set_list_failed(true);
            }
        }
    });
}

fn group_row(g: &GroupInfo) -> SyncGroup {
    SyncGroup {
        id: g.group_id.as_str().into(),
        name: g.group_name.as_str().into(),
        members: together::unique(&g.participants).join(", ").into(),
        state_label: together::state_label(g.state, false).into(),
        state: together::state_key(g.state).into(),
    }
}

fn create(app: &AppRef, name: String) {
    let Some(client) = app.jf() else { return };
    let name = if name.is_empty() { together::default_name(&session_user()) } else { name };
    remember(Try::Create(name.clone()));
    app.on_ui(|w| set_busy(w, "create"));
    CREATING.set(true);
    let socket = line::connect(app);
    let app2 = app.clone();
    app.spawn(
        async move {
            socket.await?;
            client.syncplay_create(&name).await
        },
        move |w, result| {
            set_busy(w, "");
            match result {
                Ok(info) => {
                    // Otherwise the GroupJoined update on the socket does this.
                    if let Some(info) = info {
                        joined(&app2, w, info, false);
                    }
                    share_current(&app2);
                }
                Err(e) => {
                    CREATING.set(false);
                    show_error(w, "Couldn't create the group", &e);
                }
            }
        },
    );
}

/// Creating a group while watching something: the group starts with it,
/// at the current position.
fn share_current(app: &AppRef) {
    let (Some(client), Some(id), Some(mpv)) = (app.jf(), crate::player::current_item_id(), crate::player::mpv()) else {
        return;
    };
    let position = mpv.get_property::<f64>("time-pos").unwrap_or(0.0);
    app.rt.spawn(async move {
        if let Err(e) = client.syncplay_set_queue(&[id], 0, secs_to_ticks(position)).await {
            log::warn!("syncplay: couldn't share what's playing: {e}");
        }
    });
}

fn join(app: &AppRef, group_id: String) {
    let Some(client) = app.jf() else { return };
    CREATING.set(false);
    remember(Try::Join(group_id.clone()));
    let target = group_id.clone();
    app.on_ui(move |w| set_busy(w, &target));
    let socket = line::connect(app);
    app.spawn(
        async move {
            socket.await?;
            client.syncplay_join(&group_id).await
        },
        |w, result| {
            set_busy(w, "");
            if let Err(e) = result {
                show_error(w, "Couldn't join the group", &e);
            }
        },
    );
}

fn leave(app: &AppRef) {
    let Some(client) = app.jf() else { return };
    app.on_ui(|w| set_busy(w, "leave"));
    let app2 = app.clone();
    app.spawn(async move { client.syncplay_leave().await }, move |w, result| {
        set_busy(w, "");
        if let Err(e) = result {
            // Already out on the server side is fine.
            log::info!("syncplay leave: {e}");
        }
        left(&app2, w, None);
        refresh_groups(&app2);
    });
}

// ===========================================================================
// Group membership
// ===========================================================================

/// `reconnected`: after the connection was lost.
fn joined(app: &AppRef, w: &AppWindow, info: GroupInfo, reconnected: bool) {
    if with_group(|g| g.id() == info.group_id) == Some(true) {
        if with_group(|g| g.joined_again(info, reconnected)) == Some(true)
            && let Some(client) = app.jf()
        {
            line::ignore_wait(&**app, client, true);
        }
        show_group(w);
        return;
    }
    let name = info.group_name.clone();
    let created = CREATING.take();
    let number = GROUPS.get() + 1;
    GROUPS.set(number);
    GROUP.with(|g| *g.borrow_mut() = Some(Group::new(info, number)));
    show_group(w);
    let text = if created && crate::player::current_item_id().is_some() {
        format!("Created {name}")
    } else if created { format!("Created {name}. Play something to start") } else { format!("Joined {name}") };
    app.toast(text, false);
    line::start_clock(app);
}

fn left(app: &AppRef, w: &AppWindow, message: Option<&str>) {
    let was_in = GROUP.with(|g| g.borrow_mut().take()).is_some();
    LINE.stop_clock();
    RECONNECTED.set(false);
    // What plays may not have been the group's, and then has a speed of its own.
    if let Some(mpv) = crate::player::mpv() {
        crate::player::own_speed(w, mpv);
    }
    show_group(w);
    if was_in {
        match message {
            Some(m) => app.toast(m, true),
            None => app.toast_info("You left the group"),
        }
    }
}

fn show_can_watch(w: &AppWindow) {
    w.global::<SyncPlay>().set_can_watch(with_group(|g| g.can_watch()) == Some(true));
}

/// Updates the `SyncPlay` global from the group state.
fn show_group(w: &AppWindow) {
    show_can_watch(w);
    let sp = w.global::<SyncPlay>();
    let shown = GROUP.with(|g| {
        g.borrow().as_ref().map(|g| {
            (g.name().to_owned(), g.members(&session_user()), together::state_label(g.state(), true), together::state_key(g.state()))
        })
    });
    match shown {
        Some((name, members, status, key)) => {
            sp.set_in_group(true);
            sp.set_group_name(name.into());
            sp.set_member_initials(model(members.iter().map(|(_, i)| SharedString::from(i.as_str())).collect()));
            sp.set_members(model(members.into_iter().map(|(n, _)| SharedString::from(n)).collect()));
            sp.set_status(status.into());
            sp.set_state(key.into());
            clear_error(&sp);
        }
        None => {
            sp.set_in_group(false);
            sp.set_group_name("".into());
            sp.set_members(model(Vec::new()));
            sp.set_member_initials(model(Vec::new()));
            sp.set_status("".into());
            sp.set_state("".into());
            sp.set_now_playing("".into());
        }
    }
}

/// The signed-in user's name, to mark them in the member list.
fn session_user() -> String {
    APP.get().and_then(|a| a.jf()).and_then(|c| c.session()).map(|s| s.user_name).unwrap_or_default()
}

/// Re-reads the member list after someone joins or leaves.
fn refresh_members(app: &AppRef) {
    let (Some(client), Some(id)) = (app.jf(), with_group(|g| g.id().to_owned())) else {
        return;
    };
    app.spawn(async move { client.syncplay_group(&id).await }, |w, result| match result {
        Ok(info) => {
            with_group(|g| {
                if g.id() == info.group_id {
                    g.set_members(info.participants);
                }
            });
            show_group(w);
        }
        Err(e) => log::debug!("syncplay group info: {e}"),
    });
}

fn on_message(app: &AppRef, w: &AppWindow, msg: SocketMessage) {
    match msg {
        SocketMessage::SyncPlayGroupUpdate(update) => on_update(app, w, update),
        SocketMessage::SyncPlayCommand(cmd) => on_command(app, w, cmd),
        SocketMessage::Other { kind, .. } if kind.starts_with("SyncPlay") => {
            log::warn!("syncplay: couldn't read a {kind} message from the server");
        }
        _ => {}
    }
}

fn on_update(app: &AppRef, w: &AppWindow, update: GroupUpdate) {
    log::debug!("syncplay update: {update:?}");
    match update {
        GroupUpdate::GroupJoined(info) => {
            joined(app, w, info, RECONNECTED.take());
            w.global::<SyncPlay>().set_sheet_open(false);
        }
        // Something asked before the group was joined again.
        GroupUpdate::NotInGroup if RECONNECTED.get() => {}
        GroupUpdate::GroupLeft(_) | GroupUpdate::NotInGroup => left(app, w, None),
        GroupUpdate::GroupDoesNotExist => {
            if active() {
                left(app, w, Some("The group no longer exists"));
            } else {
                let sp = w.global::<SyncPlay>();
                clear_error(&sp);
                sp.set_error("That group no longer exists.".into());
                refresh_groups(app);
            }
        }
        GroupUpdate::LibraryAccessDenied => {
            // Not let back in after the connection was lost.
            if RECONNECTED.get() {
                left(app, w, None);
            }
            app.toast("You don't have access to what the group is playing", true);
        }
        GroupUpdate::UserJoined(name) => {
            app.toast_info(format!("{name} joined the group"));
            refresh_members(app);
        }
        GroupUpdate::UserLeft(name) => {
            app.toast_info(format!("{name} left the group"));
            refresh_members(app);
        }
        GroupUpdate::StateUpdate { state, .. } => {
            with_group(|g| g.set_state(state, &LINE.now()));
            show_group(w);
        }
        GroupUpdate::PlayQueue(queue) => on_queue(app, w, queue),
        GroupUpdate::Other(what) => log::info!("syncplay: unhandled group update: {what}"),
        _ => {}
    }
}

// ===========================================================================
// Queue and commands from the server
// ===========================================================================

fn on_queue(app: &AppRef, w: &AppWindow, queue: PlayQueue) {
    let Some((queued, before, item)) = with_group(|g| {
        let before = g.item().map(str::to_owned);
        let queued = g.on_queue(queue, &LINE.now());
        (queued, before, g.item().map(str::to_owned))
    }) else {
        return;
    };
    show_now_playing(app, w, item, before);
    do_queued(app, w, queued);
}

fn do_queued(app: &AppRef, w: &AppWindow, queued: Queued) {
    show_can_watch(w);
    match queued {
        Queued::Nothing => {}
        Queued::Stop => crate::player::stop(app, w),
        Queued::Play { item, at, report } => {
            if let Some(client) = app.jf() {
                line::report(&**app, client, report);
            }
            if let Some(mpv) = crate::player::mpv() {
                crate::player::set_speed(mpv, 1.0);
            }
            crate::player::play_for_group(app, w, item, at);
        }
    }
}

/// Puts the title the group is on in the sheet ("Meridian · S2 · E5 ·
/// Low Water"), fetching it when the item changed.
fn show_now_playing(app: &AppRef, w: &AppWindow, item: Option<String>, before: Option<String>) {
    let Some(id) = item else {
        w.global::<SyncPlay>().set_now_playing("".into());
        return;
    };
    if before.as_deref() == Some(id.as_str()) && !w.global::<SyncPlay>().get_now_playing().is_empty() {
        return;
    }
    let Some(client) = app.jf() else { return };
    app.spawn(async move { client.item(&id).await }, |w, result| match result {
        Ok(item) => {
            if !active() {
                return;
            }
            let sp = w.global::<SyncPlay>();
            sp.set_now_playing(together::title_of(&item).into());
            sp.set_safe_now_playing(together::safe_title_of(&item).into());
        }
        Err(e) => log::debug!("syncplay now playing: {e}"),
    });
}

/// The player finished loading a file.
pub fn on_file_loaded(_app: &AppRef) {
    with_group(Group::file_loaded);
}

fn position(mpv: &Mpv) -> Option<f64> {
    mpv.get_property::<f64>("time-pos").ok()
}

fn on_command(app: &AppRef, w: &AppWindow, cmd: Command) {
    log::debug!("syncplay command: {cmd:?}");
    let at = crate::player::mpv().and_then(position);
    match with_group(|g| g.on_command(&cmd, at, &LINE.now())) {
        None | Some(Commanded::Nothing) => {}
        Some(Commanded::Stop) => {
            if app.route() == Route::Player {
                crate::player::stop(app, w);
            }
        }
        Some(Commanded::Do { acts, later }) => {
            let Some(mpv) = crate::player::mpv() else { return };
            acts.into_iter().for_each(|act| apply(mpv, act));
            let Some(order) = later else { return };
            let delay = order.delay(&LINE.now());
            if delay < Duration::from_millis(5) {
                due(mpv, &order);
            } else {
                slint::Timer::single_shot(delay, move || due(mpv, &order));
            }
        }
    }
}

fn due(mpv: &Mpv, order: &Order) {
    let at = position(mpv);
    let acts = with_group(|g| g.due(order, at, &LINE.now())).unwrap_or_default();
    acts.into_iter().for_each(|act| apply(mpv, act));
}

fn apply(mpv: &Mpv, act: Act) {
    log::debug!("syncplay: {act:?}");
    match act {
        Act::Seek(secs) => {
            crate::player::ordered_jump(mpv, secs);
        }
        Act::Jump(secs) => {
            crate::player::group_jumps(secs);
            crate::player::ordered_jump(mpv, secs);
        }
        Act::Pause(pause) => crate::player::pause_for_group(mpv, pause),
        Act::Speed(speed) => crate::player::set_speed(mpv, speed),
    }
}

// ===========================================================================
// Called by the player
// ===========================================================================

/// Called on every player poll while a file plays.
pub fn tick(app: &AppRef, mpv: &Mpv, at: Option<f64>, paused: bool, buffering: bool, seeking: bool) {
    let Some(client) = app.jf() else { return };
    // Ready mustn't go out too early: before that mpv is asked again, as these
    // may be from before the seek.
    let ready = !seeking && !buffering && with_group(|g| g.owes_ready()) == Some(true);
    let (at, buffering, seeking) = if ready {
        let flag = |name| mpv.get_property::<bool>(name).unwrap_or(false);
        (position(mpv), flag("paused-for-cache"), flag("seeking"))
    } else {
        (at, buffering, seeking)
    };
    let Some(position) = at else { return };
    let look = Look { position, paused, buffering, seeking };
    let Some(step) = with_group(|g| g.tick(look, &LINE.now())) else { return };
    if let Some(act) = step.act {
        apply(mpv, act);
    }
    if let Some(report) = step.report {
        line::report(&**app, client, report);
    }
}

/// Centre status in the player while the group waits.
pub fn player_status() -> &'static str {
    if with_group(|g| g.waits()) == Some(true) { "Waiting for the group…" } else { "" }
}

/// True while this player plays the group's item (as opposed to being in a
/// group with nothing of the group's loaded here).
pub fn playing_for_group() -> bool {
    with_group(|g| g.plays_here()).unwrap_or(false)
}

fn group_client(app: &AppRef) -> Option<jellyfin::Client> {
    if playing_for_group() { app.jf() } else { None }
}

/// Playing for a group: SyncPlay sets the speed.
pub fn in_group() -> bool {
    APP.get().is_some_and(|app| group_client(app).is_some())
}

/// Play / pause pressed. In a group, asks the server; returns false when
/// not playing for a group (the player handles it).
pub fn request_toggle_pause(app: &AppRef, mpv: &Mpv) -> bool {
    if group_client(app).is_none() {
        return false;
    }
    let paused = mpv.get_property::<bool>("pause").unwrap_or(true);
    with_group(|g| g.toggles_to_pause(paused)).is_some_and(|pause| request_pause(app, pause))
}

/// Whether a pause now is someone's doing. A Watch Together group also
/// pauses everyone while it waits for a member or a seek.
pub fn paused_by_hand() -> bool {
    with_group(|g| g.paused_by_hand()).unwrap_or(true)
}

/// Pause or play, whatever the group does now. In a group, asks the server;
/// returns false when not playing for a group.
pub fn request_pause(app: &AppRef, pause: bool) -> bool {
    let Some(client) = group_client(app) else { return false };
    line::send(&**app, "pause/unpause", async move {
        if pause { client.syncplay_pause().await } else { client.syncplay_unpause().await }
    });
    true
}

/// Pauses for everyone in the group; false when not playing for one.
pub fn pause_group() -> bool {
    APP.get().is_some_and(|app| request_pause(app, true))
}

/// A jump. In a group, asks the server to take everyone there.
pub fn request_seek(secs: f64) -> bool {
    let Some(app) = APP.get() else { return false };
    let Some(client) = group_client(app) else { return false };
    let ticks = secs_to_ticks(secs);
    line::send(&**app, "seek", async move { client.syncplay_seek(ticks).await });
    true
}

/// Speed changes are refused while playing for a group: SyncPlay keeps
/// everyone at normal speed.
pub fn refuse_speed_change() -> bool {
    let Some(app) = APP.get() else { return false };
    if group_client(app).is_none() {
        return false;
    }
    app.toast_info("Speed stays at 1× while watching together");
    true
}

/// Steps by frame are refused too: the group's server only knows jumps for
/// everyone.
pub fn refuse_frame_step() -> bool {
    let Some(app) = APP.get() else { return false };
    if group_client(app).is_none() {
        return false;
    }
    app.toast_info("No steps by frame while watching together");
    true
}

/// Next-episode button / N key while playing for a group: the server moves
/// the group to the next queue entry. With nothing queued after this one,
/// `fallback` (the show's next episode) becomes the group's new queue.
pub fn request_next(app: &AppRef, w: &AppWindow, fallback: Option<String>) -> bool {
    let Some(client) = group_client(app) else { return false };
    if let Some((entry, _, true)) = with_group(|g| g.neighbours()).flatten() {
        line::send(&**app, "next", async move { client.syncplay_next(&entry).await });
    } else if let Some(id) = fallback {
        request_play(app, w, id, true);
    }
    true
}

/// Previous-episode button / P key while playing for a group.
pub fn request_previous(app: &AppRef, w: &AppWindow, fallback: Option<String>) -> bool {
    let Some(client) = group_client(app) else { return false };
    if let Some((entry, true, _)) = with_group(|g| g.neighbours()).flatten() {
        line::send(&**app, "previous", async move { client.syncplay_previous(&entry).await });
    } else if let Some(id) = fallback {
        request_play(app, w, id, true);
    }
    true
}

/// Play pressed somewhere in the app. In a group this replaces the
/// group's queue (a show queues the following episodes too).
pub fn request_play(app: &AppRef, w: &AppWindow, id: String, resume: bool) -> bool {
    if !active() {
        return false;
    }
    let Some(client) = app.jf() else { return false };
    w.set_status_text("Starting for the group…".into());
    let app2 = app.clone();
    app.spawn(
        async move {
            let (ids, start) = group_queue(&app2, &client, &id, resume).await?;
            client.syncplay_set_queue(&ids, 0, start).await
        },
        {
            let app = app.clone();
            move |w, result| {
                w.set_status_text("".into());
                match result {
                    Ok(()) => app.toast("Playing for the group", false),
                    Err(e) => crate::library::report(&app, w, "Couldn't start it for the group", &e),
                }
            }
        },
    );
    true
}

/// The items to queue for `id` and where to start the first one.
async fn group_queue(
    app: &AppRef,
    client: &jellyfin::Client,
    id: &str,
    resume: bool,
) -> jellyfin::Result<(Vec<String>, i64)> {
    let item = client.item(id).await?;
    // Jellyfin looks past a season that is being watched again.
    let next = match item.kind {
        ItemKind::Series => crate::rewatch::shown(app, client, &item.id).await.next,
        _ => None,
    };
    let item = kuragari_core::play::playable(client, item, next, |i| crate::downloads::show_kept_marks(app, [i])).await?;
    let item = crate::versions::settle(app, client, item, crate::versions::Which::Main).await;
    // "Rewind when resuming" applies here too, as in solo play.
    let start = if resume {
        let rewind = crate::prefs::get().rewind_on_resume;
        secs_to_ticks(crate::player::resume_position(ticks_to_secs(item.resume_position_ticks()), rewind))
    } else {
        0
    };
    let again = crate::player::rewatched_next(app, client, &item).await;
    Ok((together::queue_from(client, &item, |i| crate::downloads::with_unsent(app, i), again).await, start))
}

/// The file ended. `None`: not playing for a group. `Some(true)`: the
/// server moves the group to the next item; `Some(false)`: the queue is done.
pub fn on_end_of_file(app: &AppRef) -> Option<bool> {
    let client = group_client(app)?;
    let ended = with_group(Group::file_ended)?;
    let goes_on = ended != Ended::Over;
    if let Ended::AskNext(entry) = ended {
        line::send(&**app, "next", async move { client.syncplay_next(&entry).await });
    }
    Some(goes_on)
}

/// Playback of the group's item failed here (couldn't load it, the stream
/// broke off): the group must not wait for a Ready that never comes, so
/// this does what [`on_local_stop`] does. No-op when not playing for a group.
pub fn on_playback_failed(app: &AppRef) {
    if group_client(app).is_none() {
        return;
    }
    log::info!("syncplay: playback failed here; the group goes on without us");
    on_local_stop(app);
    app.toast_info("The group goes on without you. Play something for the group to rejoin.");
}

/// The user closed the player while in a group: keep the group going
/// without waiting for us. Playing something for the group brings us back.
pub fn on_local_stop(app: &AppRef) {
    let Some(client) = group_client(app) else { return };
    if with_group(Group::stop_here) == Some(true) {
        line::ignore_wait(&**app, client, true);
    }
}
