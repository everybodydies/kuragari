//! One frame back or forward, with `,` and `.` while the video is paused.
//! Neither ever pauses it: mpv's own commands do, so none is sent while it
//! plays.

use super::*;
use watch::Watched;

/// The least time between two steps of a held key, in seconds and in frames.
/// mpv plays the frame it steps to for as long as it lasts and does every step
/// it was told, so faster ones would go on after the key is let go.
const HELD_PACE: f64 = 0.05;
const HELD_FRAMES: f64 = 1.2;
/// No steps this close to the end (seconds): past the last frame mpv ends the
/// file, and the next episode would start.
const END: f64 = 0.5;

thread_local! {
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Steps one frame. `held`: a repeat of a held key. False while the video
/// plays, when nothing was done. `marking`: a part to skip is being marked,
/// which keeps further from the end, as [`within_reach`] does.
pub(super) fn step(mpv: &Mpv, forward: bool, held: bool, marking: bool) -> bool {
    if !watch::will_be_paused() {
        return false;
    }
    let now = Instant::now();
    let Watched { speed, fps, duration, loaded_to, .. } = watch::get();
    let from = SESSION.with(|s| {
        let s = s.borrow();
        // A held skip key still has its exact seek to come.
        let session = s.as_ref().filter(|s| s.started && s.held_skip.is_none())?;
        Some((session.heading(), eof_duration(session)))
    });
    let Some((at, length)) = from else { return true };
    let length = last_frame_by(length, duration, loaded_to);
    let keep = if marking { KEEP_FROM_END } else { END };
    let too_fast = held && LAST.get().is_some_and(|last| now.duration_since(last) < pace(speed, fps));
    if too_fast || forward && length > 0.0 && at + keep >= length {
        return true;
    }
    let sent = if forward { watch::step_forward(mpv) } else { watch::step_back(mpv, at) };
    if sent {
        LAST.set(Some(now));
        SESSION.with(|s| {
            if let Some(session) = s.borrow_mut().as_mut() {
                // Play goes on from this very frame.
                session.starts_here = true;
            }
        });
    }
    true
}

pub(super) fn pace(speed: f64, fps: Option<f64>) -> Duration {
    let frame = fps.filter(|f| *f > 1.0).map_or(0.0, |f| HELD_FRAMES / f);
    Duration::from_secs_f64(HELD_PACE.max(frame) / speed.clamp(0.1, 1.0))
}

/// When the video ends. A converted one can be a little shorter than the
/// server says (`length`), which shows once mpv has loaded all there is.
pub(super) fn last_frame_by(length: f64, duration: Option<f64>, loaded_to: Option<f64>) -> f64 {
    match (duration, loaded_to) {
        (Some(d), Some(loaded)) if d > 0.0 && loaded + END >= d => length.min(d),
        _ => length,
    }
}
