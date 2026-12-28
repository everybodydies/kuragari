//! Every jump to another spot in the video: the seek bar, the skip buttons and
//! keys, chapters, skipping a part, playing on a little earlier, and a Watch
//! Together group's orders. One way for all of them, so that each keeps to the
//! group, holds the seek bar where it goes, and is reported to Jellyfin.
//!
//! An exact jump takes mpv longer than one to the nearest keyframe. While a
//! key is held that would show no picture at all, so the jumps in between go
//! to keyframes, and an exact one follows when they stop.

use super::*;

/// This long after the last repeat of a held key, playback goes to the exact
/// spot. Keys repeat every 25 to 100 ms; at a slower rate there is time for
/// an exact picture in between.
const SETTLE: Duration = Duration::from_millis(120);

thread_local! {
    static TIMER: slint::Timer = slint::Timer::default();
}

/// How the user goes to a spot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum How {
    /// Dragging along the seek bar: the picture nearby, until it is let go.
    /// In a group nothing moves before that.
    Preview,
    /// A repeat of a held key.
    Held,
    Exact,
}

/// Takes the user to `target`, or in a Watch Together group everyone.
pub(super) fn to(mpv: &'static Mpv, ui: &slint::Weak<AppWindow>, target: f64, how: How) {
    let show = |went| {
        if note(target, went)
            && let Some(w) = ui.upgrade()
        {
            w.set_position(target as f32);
        }
    };
    // A held key only settles outside a group.
    let arrives = how == How::Exact || how == How::Held && crate::syncplay::playing_for_group();
    let ask = SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let session = s.as_mut().filter(|session| session.started)?;
        session.skipping.jumps_to(target, arrives)
    });
    if let Some((kind, w)) = ask.zip(ui.upgrade()) {
        ask_where(&w, kind);
    }
    if how == How::Preview {
        if !crate::syncplay::playing_for_group() && watch::seek(mpv, target, false) {
            note(target, Went::Sent(how));
        }
        return;
    }
    if crate::syncplay::request_seek(target) {
        show(Went::Asked);
        return;
    }
    let sent = watch::seek(mpv, target, how == How::Exact);
    if sent {
        show(Went::Sent(how));
    }
    FORCE_REPORT.set(true);
    if sent && how == How::Held {
        let ui = ui.clone();
        TIMER.with(|t| t.start(slint::TimerMode::SingleShot, SETTLE, move || settle(mpv, &ui)));
    }
}

/// The key was let go. Any other jump since then has cleared `held_skip`.
fn settle(mpv: &'static Mpv, ui: &slint::Weak<AppWindow>) {
    if let Some(target) = SESSION.with(|s| s.borrow_mut().as_mut()?.held_skip.take()) {
        to(mpv, ui, target, How::Exact);
    }
}

/// A jump the player makes by itself, such as past the intro. The window
/// follows with the next poll.
pub(super) fn by_player(mpv: &Mpv, target: f64) {
    send_by_player(target, || watch::seek(mpv, target, true));
}

/// The same to the very end, `duration`, which finishes the episode.
pub(super) fn to_end(mpv: &Mpv, duration: f64) {
    send_by_player(duration, || watch::send(mpv, &["seek", "100", "absolute-percent+exact"]));
}

fn send_by_player(target: f64, send: impl FnOnce() -> bool) {
    if crate::syncplay::request_seek(target) {
        note(target, Went::Ordered);
        return;
    }
    if send() {
        note(target, Went::Sent(How::Exact));
    }
    FORCE_REPORT.set(true);
}

/// The group's order. Waits for mpv, as what the group does next goes by it.
pub(crate) fn ordered(mpv: &Mpv, target: f64) {
    note(target, Went::Ordered);
    watch::before_seek(mpv, target);
    try_command(mpv, "seek", &[&format!("{:.3}", target.max(0.0)), "absolute+exact"]);
}

/// Someone in the group jumped to `target`, before the order to go there.
pub(crate) fn group_jumps(target: f64) {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut() {
            session.skipping.group_jumps_to(target);
        }
    });
}

/// Where the next skip starts from: the spot the last jump is on its way to,
/// so that quick ones add up, or else where playback is. A held key's
/// keyframes may be close to its spot without being there.
pub(super) fn base() -> f64 {
    SESSION.with(|s| s.borrow().as_ref().map_or(0.0, Session::heading))
}

/// What became of a jump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Went {
    /// mpv took it.
    Sent(How),
    /// The user asked the group for it: its server orders it in a moment.
    Asked,
    /// The group ordered it, or the player asked the group by itself.
    Ordered,
}

/// See [`Session::jumped`]. Whether a file is playing.
pub(super) fn note(target: f64, went: Went) -> bool {
    SESSION.with(|s| {
        s.borrow_mut().as_mut().is_some_and(|session| {
            session.jumped(target, went, Instant::now());
            session.started
        })
    })
}

impl Session {
    /// See [`base`].
    pub(super) fn heading(&self) -> f64 {
        self.held_skip.or(self.landing.map(|l| l.target())).unwrap_or(self.position)
    }

    pub(super) fn jumped(&mut self, target: f64, went: Went, now: Instant) {
        if !matches!(went, Went::Sent(How::Preview | How::Held) | Went::Ordered) {
            self.skipping.arrived();
        }
        match went {
            // The target counts as the position at once, so an EOF that comes
            // before the next poll (credits that run to the end were skipped)
            // is judged from where playback went.
            Went::Sent(how) if self.started => {
                self.position = target;
                self.starts_here = true;
                self.landing = (how != How::Preview).then(|| Landing::new(target, now));
                self.held_skip = (how == How::Held).then_some(target);
            }
            Went::Asked if self.started => self.landing = Some(Landing::new(target, now)),
            Went::Sent(_) | Went::Asked => {}
            // The answer to what the user asked for keeps the bar where it is;
            // anywhere else, the user's own jump no longer counts.
            Went::Ordered => {
                self.landing = self.landing.filter(|l| l.is_to(target));
                self.held_skip = None;
                self.starts_here = true;
            }
        }
    }
}
