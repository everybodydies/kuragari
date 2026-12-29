//! What mpv is doing, without asking. After a seek mpv waits (up to 0.2 s at
//! a time) for the window to draw a frame; a window that waits for mpv's
//! answer meanwhile can't, and both stand still. So mpv reports these by
//! itself, and seeks are sent without waiting for them.

use std::ffi::CString;

use libmpv2::Format;
use libmpv2::events::PropertyData;

use kuragari_core::subtitles::are_pictures;

use super::*;

/// mpv's state as of the last poll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Watched {
    pub(super) position: Option<f64>,
    pub(super) duration: Option<f64>,
    /// How far the video has loaded.
    pub(super) loaded_to: Option<f64>,
    pub(super) paused: bool,
    pub(super) buffering: bool,
    /// Paused, buffering or still jumping.
    pub(super) idle: bool,
    pub(super) seeking: bool,
    pub(super) speed: f64,
    /// Frames a second.
    pub(super) fps: Option<f64>,
    /// See `rebuffer.rs`.
    pub(super) wait: Option<f64>,
    /// The subtitles shown are pictures (see [`are_pictures`]).
    pub(super) picture_subs: bool,
}

const NUMBERS: [&str; 6] = ["speed", "container-fps", "time-pos", "duration", "demuxer-cache-time", rebuffer::OPTION];
const SUBTITLES: &str = "current-tracks/sub/codec";
const VISIBLE: &str = "sub-visibility";
const FLAGS: [&str; 4] = ["pause", "paused-for-cache", "core-idle", "seeking"];

/// mpv steps to the next frame by playing it, and says so. For this long
/// after a step, and until it says that it paused again, that counts as paused
/// still, or the controls and Jellyfin would take it for playing.
const STEP_TIME: Duration = Duration::from_millis(500);
/// How long mpv may take to report a pause or play it was sent. It says
/// nothing when that changes nothing.
const TOGGLE_TIME: Duration = Duration::from_secs(2);

/// The last step to the next frame.
#[derive(Debug, Clone, Copy)]
struct Step {
    since: Instant,
    /// The last mpv has said since is that it is paused.
    over: bool,
}

thread_local! {
    static SENDER: RefCell<Option<Mpv>> = const { RefCell::new(None) };
    static STEP: Cell<Option<Step>> = const { Cell::new(None) };
    /// The pause (true) or play last sent, until mpv reports it.
    static TOGGLED: Cell<Option<(bool, Instant)>> = const { Cell::new(None) };
    /// The seek that subtitles are hidden for.
    static HIDDEN: Cell<Option<Landing>> = const { Cell::new(None) };
    static WATCHED: Cell<Watched> = const {
        Cell::new(Watched {
            position: None,
            duration: None,
            loaded_to: None,
            paused: false,
            buffering: false,
            idle: true,
            seeking: false,
            speed: 1.0,
            fps: None,
            wait: None,
            picture_subs: false,
        })
    };
}

impl Watched {
    pub(super) fn set(&mut self, name: &str, value: &PropertyData) {
        let number = if let PropertyData::Double(v) = value { Some(*v) } else { None };
        let flag = if let PropertyData::Flag(v) = value { Some(*v) } else { None };
        match name {
            "speed" => self.speed = number.unwrap_or(1.0),
            "container-fps" => self.fps = number,
            "time-pos" => self.position = number,
            "duration" => self.duration = number,
            "demuxer-cache-time" => self.loaded_to = number,
            rebuffer::OPTION => self.wait = number,
            "pause" => self.paused = flag.unwrap_or(false),
            "paused-for-cache" => self.buffering = flag.unwrap_or(false),
            "core-idle" => self.idle = flag.unwrap_or(true),
            SUBTITLES => self.picture_subs = matches!(value, PropertyData::Str(codec) if are_pictures(codec)),
            "seeking" => self.seeking = flag.unwrap_or(false),
            _ => {}
        }
    }
}

pub(super) fn start(mpv: &Mpv) {
    let numbers = NUMBERS.map(|n| (n, Format::Double));
    let all = numbers.into_iter().chain(FLAGS.map(|n| (n, Format::Flag))).chain([(SUBTITLES, Format::String)]);
    for (name, format) in all {
        if let Err(e) = mpv.observe_property(name, format, 0) {
            log::warn!("can't follow mpv's {name}: {e}");
        }
    }
}

/// mpv reported a change.
pub(super) fn note(name: &str, value: &PropertyData) {
    let mut now = WATCHED.with(Cell::get);
    now.set(name, value);
    WATCHED.with(|w| w.set(now));
    if name == "pause" {
        STEP.set(STEP.get().map(|step| Step { over: now.paused, ..step }));
        TOGGLED.set(TOGGLED.get().filter(|(pause, _)| *pause != now.paused));
    }
}

/// A file was just loaded: asks mpv for everything once, as what it reported
/// last may still be from the file before, and it doesn't repeat a value that
/// is the same.
pub(super) fn refresh(mpv: &Mpv) {
    let number = |name| mpv.get_property::<f64>(name).ok();
    let flag = |name| mpv.get_property::<bool>(name).ok();
    let now = Watched {
        position: number("time-pos"),
        duration: number("duration"),
        loaded_to: number("demuxer-cache-time"),
        paused: flag("pause").unwrap_or(false),
        buffering: flag("paused-for-cache").unwrap_or(false),
        idle: flag("core-idle").unwrap_or(true),
        seeking: flag("seeking").unwrap_or(false),
        speed: number("speed").unwrap_or(1.0),
        fps: number("container-fps"),
        wait: number(rebuffer::OPTION),
        picture_subs: mpv.get_property::<String>(SUBTITLES).is_ok_and(|codec| are_pictures(&codec)),
    };
    WATCHED.with(|w| w.set(now));
}

pub(super) fn get() -> Watched {
    let mut now = WATCHED.with(Cell::get);
    if STEP.get().is_some_and(|step| step.since.elapsed() < STEP_TIME || !step.over && !now.paused) {
        now.paused = true;
        now.idle = true;
    }
    now
}

/// Paused, once mpv has done what it was sent.
pub(super) fn will_be_paused() -> bool {
    let sent = TOGGLED.get().filter(|(_, at)| at.elapsed() < TOGGLE_TIME);
    sent.map_or_else(|| get().paused, |(pause, _)| pause)
}

/// Sends the step to the next frame. Only while paused.
pub(super) fn step_forward(mpv: &Mpv) -> bool {
    let sent = send(mpv, &["frame-step"]);
    if sent {
        STEP.set(Some(Step { since: Instant::now(), over: false }));
    }
    sent
}

/// Sends the step to the frame before the one at `from`. It is a seek, but
/// mpv leaves it out while it is still on its way to the last one.
pub(super) fn step_back(mpv: &Mpv, from: f64) -> bool {
    let begun = HIDDEN.get().is_some_and(|to| to.begun);
    if hides_for(from) {
        if begun {
            self::begun();
        }
        send(mpv, &["set", VISIBLE, "no"]);
    }
    send(mpv, &["frame-back-step"])
}

/// Called by the poll: a step whose frame doesn't come, as it has to load
/// first, is given up. Else mpv would play on once it is there.
pub(super) fn give_up_step(mpv: &Mpv) {
    let late = STEP.get().is_some_and(|step| !step.over && step.since.elapsed() >= STEP_TIME);
    if late && !WATCHED.with(Cell::get).paused {
        send_now(mpv, &["set", "pause", "yes"]);
    }
}

/// Something else starts or pauses the video now, not over [`send`].
pub(super) fn forget_step() {
    STEP.set(None);
    TOGGLED.set(None);
}

/// Sends a command without waiting for mpv to carry it out. One that is waited
/// for may overtake it, so all seeks of the player itself go this way.
///
/// Its reply can't be turned off, and a refusal would look like the end of the
/// file to the poll. So it goes over a connection of its own.
/// Returns whether mpv took it.
pub(super) fn send(mpv: &Mpv, args: &[&str]) -> bool {
    let toggles = args.get(1) == Some(&"pause");
    // In the middle of a step mpv plays: a seek would leave it at that, and
    // "cycle" would pause.
    if STEP.get().is_some() && (toggles || matches!(args.first(), Some(&("seek" | "frame-back-step")))) {
        send_now(mpv, &["set", "pause", "yes"]);
    }
    if toggles {
        let pause = if args[0] == "cycle" { !will_be_paused() } else { args.get(2) == Some(&"yes") };
        TOGGLED.set(Some((pause, Instant::now())));
        STEP.set(None);
    }
    send_now(mpv, args)
}

fn send_now(mpv: &Mpv, args: &[&str]) -> bool {
    SENDER.with_borrow_mut(|sender| {
        if sender.is_none() {
            match mpv.create_client(Some("seeks")) {
                Ok(client) => *sender = Some(client),
                Err(e) => log::warn!("no second connection to mpv: {e}"),
            }
        }
        let Some(sender) = sender else { return mpv.command(args[0], &args[1..]).is_ok() };
        // mpv takes no more once too many replies are left unread.
        while let Some(reply) = sender.wait_event(0.0) {
            if let Err(e) = reply {
                log::debug!("mpv didn't do it: {e}");
            }
        }
        send_on(sender, args)
    })
}

/// As [`send`], over a connection of the caller's own, which gets the reply.
pub(super) fn send_on(mpv: &Mpv, args: &[&str]) -> bool {
    let Ok(args) = args.iter().map(|a| CString::new(*a)).collect::<Result<Vec<_>, _>>() else { return false };
    let mut pointers: Vec<_> = args.iter().map(|a| a.as_ptr()).chain([std::ptr::null()]).collect();
    // SAFETY: the handle is valid as long as `mpv`; the arguments end with a
    // null pointer, and mpv copies them before this returns.
    let code = unsafe { libmpv2_sys::mpv_command_async(mpv.ctx.as_ptr(), 0, pointers.as_mut_ptr()) };
    if code < 0 {
        log::warn!("mpv took no {:?} command: error {code}", args.first());
    }
    code >= 0
}

/// Whether subtitles must be hidden for a seek to `to` (see [`are_pictures`]).
/// They come back with [`show_subtitles`].
fn hides_for(to: f64) -> bool {
    let hides = HIDDEN.get().is_some() || get().picture_subs && !own_visibility();
    if hides {
        HIDDEN.set(Some(Landing::new(to, Instant::now())));
    }
    hides
}

/// Whether the user's own mpv lines say if subtitles are visible.
fn own_visibility() -> bool {
    crate::prefs::custom_options_list(&prefs::get().mpv_options).iter().any(|(name, _)| name == VISIBLE)
}

/// Before a seek to `to` that is waited for.
pub(super) fn before_seek(mpv: &Mpv, to: f64) {
    if hides_for(to) {
        try_set(mpv, VISIBLE, false);
    }
}

/// mpv sets off to another position.
pub(super) fn begun() {
    if let Some(mut to) = HIDDEN.get() {
        to.begun = true;
        HIDDEN.set(Some(to));
    }
}

/// Called by the poll: shows subtitles again that were hidden for a seek, once
/// mpv is there.
pub(super) fn show_subtitles(mpv: &Mpv) {
    let Watched { position, seeking, .. } = get();
    let there = |to: Landing| position.is_none_or(|p| !to.pending(p, seeking, Instant::now()));
    if HIDDEN.get().is_some_and(there) && send(mpv, &["set", VISIBLE, "yes"]) {
        HIDDEN.set(None);
    }
}

/// Sends a seek to `to` seconds.
pub(super) fn seek(mpv: &Mpv, to: f64, exact: bool) -> bool {
    if hides_for(to) {
        send(mpv, &["set", VISIBLE, "no"]);
    }
    send(mpv, &["seek", &format!("{to:.3}"), if exact { "absolute+exact" } else { "absolute+keyframes" }])
}
