//! Favourites: the heart on Details, the card actions menu's row, and what
//! Home's Favourites row asks the server for. They are Jellyfin's own
//! favourites, so every client of the account shares them.
//!
//! A change shows at once on the page and on every card, and goes back with
//! an error toast if the server says no. One request per title runs at a
//! time: a heart pressed again meanwhile sends what it ended on once the
//! first is answered, so quick presses can't reach the server out of order.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use slint::ComponentHandle;

use crate::app::{AppRef, Route, ToastKind, update_rows};
use crate::library::{favourites_changed, load_home, report};
use crate::{AppState, AppWindow};

/// Most titles Home's row holds; the library filter has them all.
pub(crate) const ROW_LEN: u32 = 50;
/// An answer that arrives this soon after a change may have been read before
/// it, so the change wins.
const SETTLES: Duration = Duration::from_secs(15);

/// A change the server hasn't confirmed yet.
#[derive(Debug, Clone, PartialEq)]
struct Change {
    /// What the server has, as far as we know.
    server: bool,
    /// What the user wants.
    want: bool,
    /// The title to name in a toast once it's done ("" for none: the heart
    /// on Details shows it by itself).
    say: String,
}

/// What to do when a request is answered.
#[derive(Debug, PartialEq)]
enum Next {
    /// The server has what the user wants.
    Done { on: bool, say: String },
    /// The user changed their mind meanwhile: send this.
    Send(bool),
    /// It didn't work: show this again. After a request that went through,
    /// or one that may have, that is the best guess.
    Failed(bool),
}

#[derive(Default)]
struct Changes {
    waiting: HashMap<String, Change>,
    /// What each title was last set to here, once the server confirmed it, and
    /// when: it wins over what was read before that.
    last: HashMap<String, (bool, Instant)>,
}

impl Changes {
    /// Notes a change. True if a request has to go out now, false if one
    /// for the title is already on its way.
    fn begin(&mut self, id: &str, on: bool, say: &str) -> bool {
        if let Some(c) = self.waiting.get_mut(id) {
            c.want = on;
            c.say = say.to_string();
            return false;
        }
        self.waiting.insert(id.to_string(), Change { server: !on, want: on, say: say.to_string() });
        true
    }

    /// The request that set `id` to `sent` was answered. None if the change
    /// is no longer ours (signed out since).
    fn answered(&mut self, id: &str, sent: bool, ok: bool, now: Instant) -> Option<Next> {
        let c = self.waiting.get_mut(id)?;
        if ok {
            c.server = sent;
            self.last.insert(id.to_string(), (sent, now));
        }
        // Also after a failure: the server may have done it and only the
        // answer got lost, so what the user wants now has to be sent.
        if c.want != sent {
            return Some(Next::Send(c.want));
        }
        let c = self.waiting.remove(id)?;
        Some(if ok { Next::Done { on: sent, say: c.say } } else { Next::Failed(c.server) })
    }

    /// [`Changes::answered`] when it leads to another request: what to send.
    /// Otherwise it changes nothing.
    fn sends_again(&mut self, id: &str, sent: bool, ok: bool, now: Instant) -> Option<bool> {
        let want = self.waiting.get(id)?.want;
        (want != sent).then(|| {
            self.answered(id, sent, ok, now);
            want
        })
    }

    /// What to show when the server said `server`, read at `read`.
    fn shown(&self, id: &str, server: bool, read: Instant) -> bool {
        if let Some(c) = self.waiting.get(id) {
            return c.want;
        }
        self.last.get(id).filter(|(_, at)| *at + SETTLES > read).map_or(server, |(on, _)| *on)
    }
}

static CHANGES: std::sync::LazyLock<Mutex<Changes>> = std::sync::LazyLock::new(Mutex::default);
/// Favourites or watched marks changed since Home last loaded them.
static HOME_BEHIND: AtomicBool = AtomicBool::new(false);

pub fn init(app: &AppRef, w: &AppWindow) {
    let a = app.clone();
    w.global::<AppState>().on_set_favourite(move |id, on| {
        if let Some(w) = a.ui.upgrade() {
            set(&a, &w, id.to_string(), on, "");
        }
    });
}

/// Forgets changes under way, on sign-out.
pub fn clear() {
    if let Ok(mut c) = CHANGES.lock() {
        *c = Changes::default();
    }
}

/// Whether to show `id` as a favourite when an answer that just came says
/// `server`: a change on its way, or only just made, wins.
pub fn shown(id: &str, server: bool) -> bool {
    shown_as_of(id, server, Instant::now())
}

/// As [`shown`], for a copy of the library read at `read`.
pub fn shown_as_of(id: &str, server: bool, read: Instant) -> bool {
    CHANGES.lock().map_or(server, |c| c.shown(id, server, read))
}

/// Something Home shows changed: it loads again when it is next shown.
pub fn mark_home_behind() {
    HOME_BEHIND.store(true, Ordering::SeqCst);
}

/// Whether Home should load again when it is next shown.
pub fn take_home_behind() -> bool {
    HOME_BEHIND.swap(false, Ordering::SeqCst)
}

/// Adds `id` to the favourites or takes it out. `say`: the title to name in
/// a toast once it's done, "" for no toast.
pub fn set(app: &AppRef, w: &AppWindow, id: String, on: bool, say: &str) {
    if app.jf().is_none() {
        return;
    }
    let send_now = CHANGES.lock().is_ok_and(|mut c| c.begin(&id, on, say));
    show(w, &id, on);
    if send_now {
        send(app, id, on);
    }
}

fn send(app: &AppRef, id: String, on: bool) {
    let Some(client) = app.jf() else { return };
    let app2 = app.clone();
    app.spawn_change(
        {
            let id = id.clone();
            async move {
                let mut on = on;
                loop {
                    let result = client.set_favorite(&id, on).await;
                    // Here, as nothing is left to send it once the window closed.
                    match CHANGES.lock().ok().and_then(|mut c| c.sends_again(&id, on, result.is_ok(), Instant::now())) {
                        Some(want) => on = want,
                        None => return (on, result),
                    }
                }
            }
        },
        move |w, (on, result)| {
            let app = app2;
            let next = CHANGES.lock().ok().and_then(|mut c| c.answered(&id, on, result.is_ok(), Instant::now()));
            match next {
                Some(Next::Send(want)) => send(&app, id, want),
                Some(Next::Done { on, say }) => {
                    if !say.is_empty() {
                        let id = id.clone();
                        app.toast_with_action(message(&say, on), ToastKind::Success, "Undo", move |app, w| {
                            set(app, w, id.clone(), !on, "");
                        });
                    }
                    remember(&id, on);
                    favourites_changed(&app, w, &id, on);
                    home_changed(&app, w);
                }
                Some(Next::Failed(server)) => {
                    show(w, &id, server);
                    remember(&id, server);
                    // A grid gone back to meanwhile may have dropped it.
                    favourites_changed(&app, w, &id, server);
                    if let Err(e) = result {
                        report(&app, w, "Couldn't change your favourites", &e);
                    }
                }
                None => {}
            }
        },
    );
}

/// Notes it in the copies of the library that cards are built from later.
fn remember(id: &str, on: bool) {
    crate::person::set_favourite(id, on);
    crate::anime_match::set_favourite(id, on);
}

/// Home's row loads again: now if it's on screen, else when it next is.
fn home_changed(app: &AppRef, w: &AppWindow) {
    if !crate::prefs::get().home_rows.shows(crate::home_rows::FAVOURITES) {
        return;
    }
    if app.route() == Route::Home {
        load_home(app, w);
    } else {
        mark_home_behind();
    }
}

/// "Added Dune to your favourites".
fn message(title: &str, on: bool) -> String {
    if on { format!("Added {title} to your favourites") } else { format!("Removed {title} from your favourites") }
}

/// Shows the state on Details and on every card for `id`.
fn show(w: &AppWindow, id: &str, on: bool) {
    let st = w.global::<AppState>();
    let mut d = st.get_details();
    if d.id == id && d.favourite != on {
        d.favourite = on;
        st.set_details(d);
    }
    crate::calendar::mark(id, |m| m.favourite = on);
    for m in crate::card_menu::card_models(w) {
        update_rows(&m, |c| c.id == id, |c| c.favourite = on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(on: bool) -> Option<Next> {
        Some(Next::Done { on, say: String::new() })
    }

    #[test]
    fn one_press_sends_once() {
        let mut c = Changes::default();
        assert!(c.begin("a", true, ""));
        assert_eq!(c.answered("a", true, true, Instant::now()), done(true));
        assert!(c.waiting.is_empty());
        // The next change starts afresh.
        assert!(c.begin("a", false, ""));
    }

    #[test]
    fn quick_presses_end_on_the_last_one() {
        let mut c = Changes::default();
        assert!(c.begin("a", true, ""));
        assert!(!c.begin("a", false, ""));
        // Another title has a request of its own.
        assert!(c.begin("b", true, ""));
        assert_eq!(c.sends_again("a", true, true, Instant::now()), Some(false));
        // The last answer is for the window.
        assert_eq!(c.sends_again("a", false, true, Instant::now()), None);
        assert_eq!(c.answered("a", false, true, Instant::now()), done(false));

        // On, off, on: the first answer is already what is wanted.
        assert!(c.begin("a", true, ""));
        c.begin("a", false, "");
        c.begin("a", true, "");
        assert_eq!(c.answered("a", true, true, Instant::now()), done(true));
    }

    #[test]
    fn a_failure_goes_back_to_what_the_server_has() {
        let mut c = Changes::default();
        c.begin("a", true, "");
        assert_eq!(c.answered("a", true, false, Instant::now()), Some(Next::Failed(false)));
        assert!(!c.shown("a", false, Instant::now()));

        // On got through, off didn't: it is still a favourite.
        c.begin("a", true, "");
        c.begin("a", false, "");
        assert_eq!(c.answered("a", true, true, Instant::now()), Some(Next::Send(false)));
        assert_eq!(c.answered("a", false, false, Instant::now()), Some(Next::Failed(true)));

        // Taken back before the failure: the server may have done it all the
        // same, so that is sent too.
        c.begin("a", true, "");
        c.begin("a", false, "");
        assert_eq!(c.answered("a", true, false, Instant::now()), Some(Next::Send(false)));
        assert_eq!(c.answered("a", false, true, Instant::now()), done(false));

        // Nothing gets through: it ends, with the error.
        c.begin("a", true, "");
        c.begin("a", false, "");
        assert_eq!(c.answered("a", true, false, Instant::now()), Some(Next::Send(false)));
        assert_eq!(c.answered("a", false, false, Instant::now()), Some(Next::Failed(false)));
        assert!(c.waiting.is_empty());
    }

    #[test]
    fn a_change_wins_over_answers_read_before_it() {
        let start = Instant::now();
        let mut c = Changes::default();
        assert!(!c.shown("a", false, start));
        c.begin("a", true, "");
        assert!(c.shown("a", false, start));
        let done = start + Duration::from_secs(60);
        c.answered("a", true, true, done);
        // Read before, or on its way while it was made.
        assert!(c.shown("a", false, start));
        assert!(c.shown("a", false, done + Duration::from_secs(1)));
        // Taken out in another app since.
        assert!(!c.shown("a", false, done + Duration::from_secs(60)));
        assert!(!c.shown("b", false, start));
    }

    #[test]
    fn an_answer_after_signing_out_is_dropped() {
        let mut c = Changes::default();
        c.begin("a", true, "");
        c = Changes::default();
        assert_eq!(c.answered("a", true, true, Instant::now()), None);
    }

    #[test]
    fn toasts_name_the_title() {
        assert_eq!(message("Dune", true), "Added Dune to your favourites");
        assert_eq!(message("Dune", false), "Removed Dune from your favourites");
    }
}
