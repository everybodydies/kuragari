//! "Trust this server?" (`ui/trust-sheet.slint`), and what Settings says of the
//! certificates that only the user trusts. What is asked, saved and forgotten is in
//! [`kuragari_core::certificates`], which both apps share. Here: the sheet, and
//! connecting anew after the answer.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kuragari_core::certificates::{self, Question, Server, Unsent};
use slint::ComponentHandle;

use crate::app::{AppRef, Route, model};
use crate::library::THIS_DEVICE;
use crate::{AppState, AppWindow, ServerTrust, TrustFact};

/// As `ConfirmButtons` waits: a question that took another's place isn't
/// answered by the click that was meant for that one.
const SETTLES: Duration = Duration::from_millis(400);

type Then = Box<dyn FnOnce(&AppRef, &AppWindow) + Send>;

/// The open question.
struct Asked {
    server: Server,
    fingerprint: String,
    is_changed: bool,
    at: Instant,
    yes: Then,
    no: Then,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);
/// Others that have a new certificate, until the question is answered.
static WAITING: Mutex<Vec<Server>> = Mutex::new(Vec::new());

fn waiting() -> MutexGuard<'static, Vec<Server>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn asked() -> MutexGuard<'static, Option<Asked>> {
    ASKED.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_trust_answer(move |yes| {
            if let Some(w) = app.ui.upgrade() {
                answer(&app, &w, yes);
            }
        });
    }
    {
        let app = app.clone();
        st.on_trust_review(move |seerr| {
            if let Some(w) = app.ui.upgrade()
                && let Some(server) = Server::of(&address(&app, seerr))
            {
                review(&app, &w, &server);
            }
        });
    }
    {
        let app = app.clone();
        st.on_trust_stop(move |seerr| {
            if let Some(w) = app.ui.upgrade()
                && let Some(server) = Server::of(&address(&app, seerr))
            {
                stop(&app, &w, &server);
            }
        });
    }
    let app2 = app.clone();
    certificates::on_news(move |server, refused| {
        let (server, is_changed, is_fine) = (server.clone(), refused.is_some_and(|r| r.instead_of.is_some()), refused.is_none());
        let app = app2.clone();
        app2.on_ui(move |w| {
            show(&app, w);
            // Signing in asks by itself, and a connection to Seerr that is being made too.
            if is_changed && is_in_use(&app, w, &server) {
                let other_is_open = asked().as_ref().is_some_and(|a| a.server != server);
                if other_is_open { waiting().push(server) } else { review(&app, w, &server) }
            } else if is_fine {
                // It has one again that is trusted.
                waiting().retain(|s| *s != server);
                if asked().take_if(|a| a.is_changed && a.server == server).is_some() {
                    w.global::<AppState>().set_trust_open(false);
                    next(&app, w);
                }
            }
        });
    });
    show(app, w);
}

fn is_connected(app: &AppRef, w: &AppWindow, seerr: bool) -> bool {
    if seerr { w.global::<AppState>().get_seerr().connected } else { app.route() != Route::SignIn }
}

fn is_in_use(app: &AppRef, w: &AppWindow, server: &Server) -> bool {
    [false, true].into_iter().any(|seerr| is_connected(app, w, seerr) && Server::of(&address(app, seerr)).as_ref() == Some(server))
}

/// Asks about the next one that has a new certificate.
fn next(app: &AppRef, w: &AppWindow) {
    let waiting = std::mem::take(&mut *waiting());
    let mut waiting = waiting.into_iter().filter(|s| is_in_use(app, w, s));
    if let Some(server) = waiting.next() {
        review(app, w, &server);
    }
    *self::waiting() = waiting.collect();
}

/// Where Jellyfin or Seerr is, "" if it isn't connected.
fn address(app: &AppRef, seerr: bool) -> String {
    let address = if seerr { crate::requests::seerr_client().map(|c| c.base_url().to_owned()) } else { app.jf().map(|c| c.base_url().to_owned()) };
    address.unwrap_or_default()
}

/// Has Settings say how it stands with both servers.
pub fn show(app: &AppRef, w: &AppWindow) {
    let standing = |seerr| {
        let now = certificates::standing(&app.store, &address(app, seerr));
        ServerTrust { since: now.since.into(), refused: now.is_refused }
    };
    let st = w.global::<AppState>();
    st.set_jellyfin_trust(standing(false));
    st.set_seerr_trust(standing(true));
}

/// Asks whether to trust the certificate that `server` was just turned down
/// for, then goes on with `yes` or `no`. False if there is nothing to ask.
pub fn ask(
    app: &AppRef,
    w: &AppWindow,
    server: &Server,
    unsent: Unsent,
    yes: impl FnOnce(&AppRef, &AppWindow) + Send + 'static,
    no: impl FnOnce(&AppRef, &AppWindow) + Send + 'static,
) -> bool {
    let Some(question) = certificates::question(&app.store, server, unsent, THIS_DEVICE) else { return false };
    show_question(w, &question);
    let Question { server, fingerprint, is_changed, .. } = question;
    *asked() = Some(Asked { server, fingerprint, is_changed, at: Instant::now(), yes: Box::new(yes), no: Box::new(no) });
    true
}

fn show_question(w: &AppWindow, question: &Question) {
    let facts = question.facts.iter().map(|f| TrustFact {
        name: f.name.into(),
        value: if f.is_print { in_two_lines(&f.value) } else { f.value.clone() }.into(),
        mono: f.is_print,
        dim: f.is_old,
    });
    let st = w.global::<AppState>();
    st.set_trust_title(question.title.into());
    st.set_trust_text(question.text.as_str().into());
    st.set_trust_facts(model(facts.collect()));
    st.set_trust_note(question.note.as_str().into());
    st.set_trust_no(question.no.into());
    st.set_trust_yes(question.yes.into());
    st.set_trust_changed(question.is_changed);
    st.set_trust_open(true);
}

/// A fingerprint has no place where a line could end by itself.
fn in_two_lines(print: &str) -> String {
    match print.match_indices(':').nth(15) {
        Some((half, _)) => format!("{}\n{}", &print[..half], &print[half + 1..]),
        None => print.to_owned(),
    }
}

/// Asks about a server that is in use.
fn review(app: &AppRef, w: &AppWindow, server: &Server) {
    ask(app, w, server, Unsent::Nothing, |_, _| look_again(), |_, _| {});
}

fn answer(app: &AppRef, w: &AppWindow, yes: bool) {
    let Some(asked) = asked().take_if(|a| !yes || a.at.elapsed() >= SETTLES) else { return };
    w.global::<AppState>().set_trust_open(false);
    if !yes {
        (asked.no)(app, w);
        next(app, w);
        return;
    }
    if !certificates::accept(&app.store, &asked.server, &asked.fingerprint) {
        app.toast("Couldn't save that you trust this server, so Kuragari will ask again the next time it starts.", true);
    }
    show(app, w);
    (asked.yes)(app, w);
    next(app, w);
}

/// What was away because of its certificate is asked at once.
fn look_again() {
    crate::downloads::look_again();
    crate::requests::look_again();
    crate::again::hurry();
}

/// No longer trusts the certificate of `server`, and lets go of every connection that
/// was made with it.
fn stop(app: &AppRef, w: &AppWindow, server: &Server) {
    if !certificates::stop(&app.store, server) {
        app.toast("Couldn't save that you stopped trusting this server, so Kuragari will trust it again the next time it starts.", true);
    }
    app.images.connect_anew();
    if let Some(client) = app.jf().filter(|c| Server::of(c.base_url()).as_ref() == Some(server)) {
        match client.anew() {
            Ok(client) => app.set_jf(Some(client)),
            Err(e) => log::warn!("connecting to the server anew: {e}"),
        }
        crate::syncplay::connect_anew();
        crate::downloads::ask_anew(app, w);
    }
    if crate::requests::seerr_client().is_some_and(|c| Server::of(c.base_url()).as_ref() == Some(server)) {
        kuragari_core::seerr_link::start(app);
    }
    show(app, w);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_cut_in_the_middle() {
        let print = vec!["AB"; 32].join(":");
        let lines = in_two_lines(&print);
        let half = vec!["AB"; 16].join(":");
        assert_eq!(lines, format!("{half}\n{half}"));
    }
}
