//! Whether a page says yet that something couldn't be refreshed. Over what
//! still shows it waits [`WAIT`]: after a short dropout the next try is
//! quicker, and nothing comes and goes. What the user asked for is answered
//! at once, and so is a page that has nothing to show. All of this is on the
//! UI thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::ComponentHandle;

use kuragari_core::away::says_gone;

use crate::AppWindow;
use crate::app::AppRef;

/// The first try after a failure comes after 5 seconds.
const WAIT: Duration = Duration::from_secs(10);
/// A failure this long after the user asked is another load's.
const ASKED: Duration = Duration::from_secs(60);

/// What there is a notice about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum About {
    Home,
    HomeSeerr,
    Grid,
    Calendar,
    MyList,
    Discover,
    Requests,
    /// The page of a title or a person.
    Page,
}

type Say = Rc<dyn Fn(&AppWindow)>;

/// Something is wrong.
struct Wrong {
    since: Instant,
    /// Until it is said.
    waits: Option<Say>,
}

#[derive(Default)]
struct Notices {
    wrong: HashMap<About, Wrong>,
    /// When the user asked, until it is said how that went.
    asked: HashMap<About, Instant>,
}

impl Notices {
    /// `say` if it is to be said now, or how long until then.
    fn fails(&mut self, about: About, now: Instant, say: Say) -> Result<Say, Duration> {
        let asked = self.is_asked(about, now);
        self.asked.remove(&about);
        let new = !self.wrong.contains_key(&about);
        let wrong = self.wrong.entry(about).or_insert_with(|| Wrong { since: now, waits: None });
        let said = !new && wrong.waits.is_none();
        let left = WAIT.saturating_sub(now - wrong.since);
        if said || asked || left.is_zero() {
            wrong.waits = None;
            return Ok(say);
        }
        wrong.waits = Some(say);
        Err(left)
    }

    fn is_asked(&self, about: About, now: Instant) -> bool {
        self.asked.get(&about).is_some_and(|at| now - *at < ASKED)
    }

    fn take_due(&mut self, about: About, now: Instant) -> Option<Say> {
        self.wrong.get_mut(&about).filter(|w| now - w.since >= WAIT)?.waits.take()
    }

    fn over(&mut self, about: About) {
        self.wrong.remove(&about);
    }
}

thread_local! {
    static NOTICES: RefCell<Notices> = RefCell::default();
}

/// The user asks for `about` again: how it goes is said at once.
pub fn asked(about: About) {
    NOTICES.with_borrow_mut(|n| n.asked.insert(about, Instant::now()));
}

/// It failed, and what was there still shows. `say` runs now or once it has
/// been so for a while, unless it is [`over`] by then.
pub fn fails(w: &AppWindow, about: About, say: impl Fn(&AppWindow) + 'static) {
    match NOTICES.with_borrow_mut(|n| n.fails(about, Instant::now(), Rc::new(say))) {
        Ok(say) => say(w),
        Err(left) => {
            let w = w.as_weak();
            slint::Timer::single_shot(left, move || {
                // Not run inside the borrow: it may call this again.
                let due = NOTICES.with_borrow_mut(|n| n.take_due(about, Instant::now()));
                if let (Some(say), Some(w)) = (due, w.upgrade()) {
                    say(&w);
                }
            });
        }
    }
}

/// It failed, and what was there still shows. That something is away is said
/// by the side bar's one notice, and the rest only to a user who asked.
pub fn failed(app: &AppRef, w: &AppWindow, about: About, text: &str) {
    let asked = NOTICES.with_borrow_mut(|n| {
        let asked = n.is_asked(about, Instant::now());
        // What may still come of it has its wait.
        let _ = n.fails(about, Instant::now(), Rc::new(|_| {}));
        asked
    });
    if asked {
        answer(app, w, text);
    }
}

/// The answer to a refresh by hand that failed.
pub fn answer(app: &AppRef, w: &AppWindow, text: &str) {
    if says_gone(text) {
        crate::sign::asked(w);
    } else {
        app.toast(text, true);
    }
}

/// The page of a title or a person didn't come, for `text`. What is there
/// stays, so that is only said to a user who asked for it again.
pub fn page_failed(app: &AppRef, w: &AppWindow, text: &str) {
    if is_asked(About::Page) {
        heard(About::Page);
        answer(app, w, text);
    }
}

/// [`page_failed`] as the server can't be reached.
pub fn page_gone(w: &AppWindow) {
    if is_asked(About::Page) {
        heard(About::Page);
        crate::sign::asked(w);
    }
}

/// Whether the user waits for how it goes.
pub fn is_asked(about: About) -> bool {
    NOTICES.with_borrow(|n| n.is_asked(about, Instant::now()))
}

/// Nothing is wrong, or the page is empty: what waits isn't said any more.
pub fn over(about: About) {
    NOTICES.with_borrow_mut(|n| n.over(about));
}

/// The load that the user asked for has ended, however it went. Not to be
/// called while it is on its way, when the page may be drawn again.
pub fn heard(about: About) {
    NOTICES.with_borrow_mut(|n| n.asked.remove(&about));
}

/// All of it is there.
pub fn answered(about: About) {
    over(about);
    heard(about);
}

/// Whether something is wrong, said or not.
pub fn is_wrong(about: About) -> bool {
    NOTICES.with_borrow(|n| n.wrong.contains_key(&about))
}

/// [`fails`] with `text`, or [`over`] with "". `show` puts it on the page.
pub fn text(w: &AppWindow, about: About, text: String, show: impl Fn(&AppWindow, &str) + 'static) {
    if text.is_empty() {
        over(about);
        show(w, "");
    } else {
        fails(w, about, move |w| show(w, &text));
    }
}

/// Signed in or out: what waited was about another account.
pub fn forget() {
    NOTICES.with_borrow_mut(|n| *n = Notices::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    fn say() -> Say {
        Rc::new(|_| {})
    }

    #[test]
    fn a_short_dropout_is_never_said() {
        let (mut n, now) = (Notices::default(), Instant::now());
        assert_eq!(n.fails(About::Home, now, say()).err(), Some(10 * SEC));
        n.over(About::Home);
        assert!(n.take_due(About::Home, now + 10 * SEC).is_none());
    }

    #[test]
    fn failing_again_doesnt_start_the_wait_over() {
        let (mut n, now) = (Notices::default(), Instant::now());
        assert!(n.fails(About::Home, now, say()).is_err());
        assert_eq!(n.fails(About::Home, now + 6 * SEC, say()).err(), Some(4 * SEC));
        assert!(n.take_due(About::Home, now + 9 * SEC).is_none());
        assert!(n.take_due(About::Home, now + 10 * SEC).is_some());
        assert!(n.take_due(About::Home, now + 10 * SEC).is_none(), "once");
        assert!(n.fails(About::Home, now + 15 * SEC, say()).is_ok(), "it shows already");
    }

    #[test]
    fn the_timer_of_an_earlier_dropout_doesnt_say_the_next_one() {
        let (mut n, now) = (Notices::default(), Instant::now());
        assert!(n.fails(About::Home, now, say()).is_err());
        n.over(About::Home);
        assert!(n.fails(About::Home, now + 8 * SEC, say()).is_err());
        assert!(n.take_due(About::Home, now + 10 * SEC).is_none());
        assert!(n.take_due(About::Home, now + 18 * SEC).is_some());
    }

    #[test]
    fn who_asked_hears_at_once() {
        let (mut n, now) = (Notices::default(), Instant::now());
        n.asked.insert(About::Home, now);
        assert!(n.fails(About::Calendar, now, say()).is_err(), "another page");
        assert!(n.fails(About::Home, now, say()).is_ok());
        n.over(About::Home);
        assert!(n.fails(About::Home, now, say()).is_err(), "only that time");
    }

    /// The page draws what it has while the answer is on its way.
    #[test]
    fn asking_outlasts_what_shows_meanwhile_but_not_for_long() {
        let (mut n, now) = (Notices::default(), Instant::now());
        n.asked.insert(About::MyList, now);
        n.over(About::MyList);
        assert!(n.fails(About::MyList, now + 5 * SEC, say()).is_ok());
        n.over(About::MyList);
        n.asked.insert(About::MyList, now);
        assert!(n.fails(About::MyList, now + 61 * SEC, say()).is_err());
    }

    #[test]
    fn an_answer_ends_what_was_asked() {
        asked(About::Home);
        over(About::Home);
        assert!(NOTICES.with_borrow(|n| n.asked.contains_key(&About::Home)), "still on its way");
        answered(About::Home);
        let failed = NOTICES.with_borrow_mut(|n| n.fails(About::Home, Instant::now(), say()));
        assert!(failed.is_err(), "a dropout after it is a new one");
        assert!(is_wrong(About::Home));
    }
}
