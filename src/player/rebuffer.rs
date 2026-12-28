//! How much has to load before playback goes on after it ran dry
//! ("Buffering…"). mpv's own answer is always 1 second, which on a slow
//! connection means a stop every few seconds.

use super::*;

/// The mpv option this sets.
pub(super) const OPTION: &str = "cache-pause-wait";
/// Seconds to load right after a start or a jump. Nothing is loaded there
/// yet, so running dry once is normal and says little about the connection.
const FRESH_WAIT: f64 = 1.0;
/// Seconds to load when playback under way runs dry.
const STALL_WAIT: f64 = 5.0;
/// Playing this long after a start or a jump counts as under way.
const UNDER_WAY: Duration = Duration::from_secs(2);

/// Follows one file, to choose between the two waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rebuffer {
    /// Just started or jumped.
    Fresh { played: Duration, buffering: bool },
    UnderWay,
    /// The user's own mpv options set the wait: leave it alone.
    Off,
}

impl Rebuffer {
    const FRESH: Self = Self::Fresh { played: Duration::ZERO, buffering: false };

    /// For a file about to be loaded.
    pub(super) fn begin(mpv: &Mpv, p: &Prefs) -> Self {
        // An `include=` file or a profile can set the wait too.
        let known = current(mpv).is_none_or(ours);
        let state = if known && !set_by_user(p) { Self::FRESH } else { Self::Off };
        state.apply(mpv);
        state
    }

    fn on_reload(&mut self, mpv: &Mpv) {
        self.change(mpv, self.after_reload());
    }

    /// Called on every poll. `playing`: the picture moves (not paused,
    /// buffering or still jumping).
    pub(super) fn tick(&mut self, mpv: &Mpv, playing: bool, buffering: bool) {
        self.change(mpv, self.after_poll(playing, buffering));
    }

    fn change(&mut self, mpv: &Mpv, next: Self) {
        if next.wait() == self.wait() {
            *self = next;
        } else if watch::get().wait.is_none_or(ours) {
            *self = next;
            next.apply(mpv);
        } else {
            // The user's mpv options were applied while this played.
            *self = Self::Off;
        }
    }

    fn apply(self, mpv: &Mpv) {
        if let Some(wait) = self.wait() {
            watch::send(mpv, &["set", OPTION, &wait.to_string()]);
        }
    }

    fn wait(self) -> Option<f64> {
        match self {
            Self::Fresh { .. } => Some(FRESH_WAIT),
            Self::UnderWay => Some(STALL_WAIT),
            Self::Off => None,
        }
    }

    fn after_reload(self) -> Self {
        match self {
            Self::Fresh { .. } | Self::UnderWay => Self::FRESH,
            Self::Off => Self::Off,
        }
    }

    fn after_poll(self, playing: bool, buffering: bool) -> Self {
        let Self::Fresh { played, buffering: was_buffering } = self else { return self };
        let played = if playing { played + POLL_INTERVAL } else { played };
        // Only the first wait after a start or a jump is a short one.
        if played >= UNDER_WAY || (was_buffering && !buffering) {
            Self::UnderWay
        } else {
            Self::Fresh { played, buffering }
        }
    }
}

/// mpv jumped to another position, or loads this one again for another audio
/// track (which sends no `Seek`).
pub(super) fn reloading(mpv: &Mpv) {
    SESSION.with(|s| {
        if let Some(session) = s.borrow_mut().as_mut().filter(|s| s.file_started) {
            session.rebuffer.on_reload(mpv);
        }
    });
}

/// The user's mpv options were applied while a file plays.
pub(super) fn options_applied(p: &Prefs) {
    if set_by_user(p) {
        SESSION.with(|s| {
            if let Some(session) = s.borrow_mut().as_mut() {
                session.rebuffer = Rebuffer::Off;
            }
        });
    }
}

/// Whether `wait` is one of those set here (or mpv's default, which is 1).
fn ours(wait: f64) -> bool {
    wait == FRESH_WAIT || wait == STALL_WAIT
}

/// The wait mpv uses now.
fn current(mpv: &Mpv) -> Option<f64> {
    mpv.get_property(OPTION).ok()
}

/// Whether the user's "mpv options" (or the testing variable) set the wait.
fn set_by_user(p: &Prefs) -> bool {
    is_users(p, OPTION)
}

/// Whether they set `option`.
pub(super) fn is_users(p: &Prefs, option: &str) -> bool {
    prefs::custom_options_list(&p.mpv_options).iter().any(|(name, _)| name == option)
        || std::env::var("KURAGARI_MPV_OPTS")
            .is_ok_and(|extra| extra.split_whitespace().any(|o| o.split_once('=').is_some_and(|(name, _)| name == option)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state after `secs` of polls.
    fn polled(mut r: Rebuffer, secs: f64, playing: bool, buffering: bool) -> Rebuffer {
        for _ in 0..(secs / POLL_INTERVAL.as_secs_f64()).round() as u32 {
            r = r.after_poll(playing, buffering);
        }
        r
    }

    #[test]
    fn a_stall_while_playing_waits_for_five_seconds() {
        let r = polled(Rebuffer::FRESH, 3.0, true, false);
        assert_eq!(r.wait(), Some(5.0));
        // And so do the ones after it.
        let r = polled(polled(r, 4.0, false, true), 0.2, true, false);
        assert_eq!(r.wait(), Some(5.0));
    }

    #[test]
    fn a_start_and_a_jump_wait_for_one_second_once() {
        let playing = polled(Rebuffer::FRESH, 60.0, true, false);
        for fresh in [Rebuffer::FRESH, playing.after_reload()] {
            assert_eq!(fresh.wait(), Some(1.0));
            // However long that second takes to load.
            let waiting = polled(polled(fresh, 0.2, true, false), 30.0, false, true);
            assert_eq!(waiting.wait(), Some(1.0));
            assert_eq!(waiting.after_poll(true, false).wait(), Some(5.0));
        }
    }

    #[test]
    fn paused_time_does_not_count_as_playing() {
        let r = polled(Rebuffer::FRESH, 60.0, false, false);
        assert_eq!(r.wait(), Some(1.0));
    }

    #[test]
    fn a_wait_set_in_the_mpv_options_is_kept() {
        let p = Prefs { mpv_options: "deband=yes\n--cache-pause-wait=1".into(), ..Prefs::default() };
        assert!(set_by_user(&p));
        assert!(!set_by_user(&Prefs::default()));
        let r = polled(Rebuffer::Off.after_reload(), 60.0, true, false);
        assert_eq!(r.wait(), None);
    }

    // The next two take the app's mpv, which is never closed. Closed here, the
    // connection `watch::send` keeps would be the last one, and closing that
    // while the test's thread ends hangs in the Windows build (seen in Wine).

    #[test]
    fn a_wait_set_elsewhere_is_kept() {
        let mpv = create_mpv(&Prefs::default()).unwrap();
        let p = Prefs::default();
        // Not mpv's own 1, so it shows when the one set at the start is there.
        try_set(mpv, OPTION, STALL_WAIT);
        // While a file plays (settings applied from the player).
        let mut r = Rebuffer::begin(mpv, &p);
        assert!(gets(mpv, FRESH_WAIT));
        try_set(mpv, OPTION, 10.0);
        watch::note(OPTION, &libmpv2::events::PropertyData::Double(10.0));
        for _ in 0..20 {
            r.tick(mpv, true, false);
        }
        assert_eq!((r, current(mpv)), (Rebuffer::Off, Some(10.0)));
        // Before it starts (an `include=` file).
        assert_eq!(Rebuffer::begin(mpv, &p), Rebuffer::Off);
        assert_eq!(current(mpv), Some(10.0));
    }

    /// Whether mpv gets `wait`, which isn't waited for, within two seconds.
    fn gets(mpv: &Mpv, wait: f64) -> bool {
        (0..200).any(|_| current(mpv) == Some(wait) || { std::thread::sleep(Duration::from_millis(10)); false })
    }

    #[test]
    fn mpv_gets_the_wait() {
        let mpv = create_mpv(&Prefs::default()).unwrap();
        let mut r = Rebuffer::begin(mpv, &Prefs::default());
        for _ in 0..20 {
            r.tick(mpv, true, false);
        }
        assert!(gets(mpv, 5.0));
        r.on_reload(mpv);
        assert!(gets(mpv, 1.0));
    }
}
