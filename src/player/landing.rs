//! Keeps the seek bar where the user put it until mpv is there. mpv carries
//! a seek out a moment later, and a Watch Together server later still; the
//! position from before would pull the thumb back and then forward again.

use super::*;

/// This close to the target counts as there (seconds). Less than the shortest
/// skip.
const NEAR: f64 = 0.9;
/// Playback may also have gone on since, at this speed at most.
const FASTEST: f64 = 4.0;
/// Not held for longer: mpv or the group may never get there.
pub(super) const PATIENCE: Duration = Duration::from_secs(3);

/// An exact seek on its way.
#[derive(Debug, Clone, Copy)]
pub(super) struct Landing {
    target: f64,
    since: Instant,
    /// mpv has set off.
    pub(super) begun: bool,
}

impl Landing {
    pub(super) fn new(target: f64, since: Instant) -> Self {
        Self { target, since, begun: false }
    }

    pub(super) fn target(&self) -> f64 {
        self.target
    }

    /// Whether a jump to `position` is the same one.
    pub(super) fn is_to(&self, position: f64) -> bool {
        (self.target - position).abs() <= NEAR
    }

    /// Whether `position`, what mpv said at `now`, is still from before the
    /// seek. `seeking`: mpv is on its way.
    pub(super) fn pending(&self, position: f64, seeking: bool, now: Instant) -> bool {
        let since = now.duration_since(self.since);
        let past = position - self.target;
        let there = self.begun && past >= -NEAR && past <= NEAR + FASTEST * since.as_secs_f64();
        seeking || !there && since < PATIENCE
    }
}

/// mpv sets off to another position.
pub(super) fn begun() {
    SESSION.with(|s| {
        if let Some(landing) = s.borrow_mut().as_mut().and_then(|s| s.landing.as_mut()) {
            landing.begun = true;
        }
    });
}

/// Whether mpv hasn't set off to the last seek. It may never: some streams
/// can't be seeked in.
pub(super) fn waiting() -> bool {
    SESSION.with(|s| s.borrow().as_ref().and_then(|s| s.landing).is_some_and(|l| !l.begun))
}

/// Where playback counts as being when mpv says `position`.
pub(super) fn settled(position: f64, seeking: bool) -> f64 {
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        let Some(session) = s.as_mut() else { return position };
        match session.landing {
            Some(landing) if landing.pending(position, seeking, Instant::now()) => landing.target,
            _ => {
                session.landing = None;
                position
            }
        }
    })
}
