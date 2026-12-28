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
    /// See `rebuffer.rs`.
    pub(super) wait: Option<f64>,
    /// The subtitles shown are pictures (see [`are_pictures`]).
    pub(super) picture_subs: bool,
}

const NUMBERS: [&str; 5] = ["speed", "time-pos", "duration", "demuxer-cache-time", rebuffer::OPTION];
const SUBTITLES: &str = "current-tracks/sub/codec";
const VISIBLE: &str = "sub-visibility";
const FLAGS: [&str; 4] = ["pause", "paused-for-cache", "core-idle", "seeking"];

thread_local! {
    static SENDER: RefCell<Option<Mpv>> = const { RefCell::new(None) };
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
    let mut now = get();
    now.set(name, value);
    WATCHED.with(|w| w.set(now));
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
        wait: number(rebuffer::OPTION),
        picture_subs: mpv.get_property::<String>(SUBTITLES).is_ok_and(|codec| are_pictures(&codec)),
    };
    WATCHED.with(|w| w.set(now));
}

pub(super) fn get() -> Watched {
    WATCHED.with(Cell::get)
}

/// Sends a command without waiting for mpv to carry it out. One that is waited
/// for may overtake it, so all seeks of the player itself go this way.
///
/// Its reply can't be turned off, and a refusal would look like the end of the
/// file to the poll. So it goes over a connection of its own.
/// Returns whether mpv took it.
pub(super) fn send(mpv: &Mpv, args: &[&str]) -> bool {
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
