//! Delete from server (`ui/server-delete-sheet.slint`), from a title's page.
//! What there is to delete, its words and how it is done are in
//! [`kuragari_core::server_delete`], which both apps share. Here: the sheet,
//! and the Undo that has to be over before anything is sent.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kuragari_core::server_delete::{self, Choice, Done, Job};
use slint::{ComponentHandle, SharedString};

use crate::app::{AppRef, Route, ToastKind, model};
use crate::{AppState, AppWindow, Opt};

/// What quitting waits for. The server goes on with what it was sent.
const QUIT_LIMIT: Duration = Duration::from_secs(10);

/// The open sheet.
struct Sheet {
    item_id: String,
    name: String,
    choices: Vec<Choice>,
    picked: usize,
}

static SHEET: Mutex<Option<Sheet>> = Mutex::new(None);
/// Goes up when the sheet opens, closes or reads again.
static SHEET_GEN: AtomicU64 = AtomicU64::new(0);
/// The items whose delete can be undone, or is on its way.
static GOING: Mutex<Vec<Going>> = Mutex::new(Vec::new());

struct Going {
    /// Unlike any other's: the same item can be confirmed again.
    number: u64,
    job: Job,
    sent: bool,
}

fn sheet() -> MutexGuard<'static, Option<Sheet>> {
    SHEET.lock().unwrap_or_else(PoisonError::into_inner)
}

fn going() -> MutexGuard<'static, Vec<Going>> {
    GOING.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_server_delete(move |id, name| {
            if let Some(w) = app.ui.upgrade() {
                open(&app, &w, id.to_string(), name.to_string());
            }
        });
    }
    {
        let app = app.clone();
        st.on_server_delete_retry(move || {
            let again = sheet().as_ref().map(|s| (s.item_id.clone(), s.name.clone()));
            if let (Some(w), Some((id, name))) = (app.ui.upgrade(), again) {
                open(&app, &w, id, name);
            }
        });
    }
    {
        let ui = app.ui.clone();
        st.on_server_delete_pick(move |i| {
            if let Some(w) = ui.upgrade() {
                pick(&w, usize::try_from(i).unwrap_or_default());
            }
        });
    }
    {
        let ui = app.ui.clone();
        st.on_server_delete_close(move || {
            if let Some(w) = ui.upgrade() {
                close(&w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_server_delete_confirm(move || {
            if let Some(w) = app.ui.upgrade() {
                confirm(&app, &w);
            }
        });
    }
    st.on_server_delete_is_typed(|name, typed| server_delete::is_typed(&name, &typed));
}

/// Seerr, if its account may delete files.
fn seerr() -> Option<seerr::Client> {
    crate::requests::seerr_client().filter(|_| crate::requests::answers_requests())
}

/// Opens the sheet for an item, called `name` until it is read.
fn open(app: &AppRef, w: &AppWindow, item_id: String, name: String) {
    let Some(client) = app.jf() else { return };
    let generation = SHEET_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let st = w.global::<AppState>();
    st.set_server_delete_question(format!("Delete {name} from the server?").into());
    st.set_server_delete_error(SharedString::new());
    st.set_server_delete_loading(true);
    st.set_server_delete_open(true);
    *sheet() = Some(Sheet { item_id: item_id.clone(), name, choices: Vec::new(), picked: 0 });
    let read = async move { server_delete::plan(&client, seerr().as_ref(), &item_id).await };
    app.spawn(read, move |w, plan| {
        if SHEET_GEN.load(Ordering::SeqCst) != generation {
            return;
        }
        let st = w.global::<AppState>();
        match plan {
            Ok(plan) => {
                let opts = plan.choices.iter().zip(0..).map(|(c, value)| Opt { label: c.label.as_str().into(), value, ..Default::default() });
                st.set_server_delete_choices(model(opts.collect()));
                if let Some(s) = sheet().as_mut() {
                    s.choices = plan.choices;
                }
                pick(w, 0);
            }
            Err(why) => st.set_server_delete_error(why.into()),
        }
        st.set_server_delete_loading(false);
    });
}

/// Shows what choice `i` deletes.
fn pick(w: &AppWindow, i: usize) {
    let mut open = sheet();
    let Some(s) = open.as_mut() else { return };
    let Some(c) = s.choices.get(i) else { return };
    let st = w.global::<AppState>();
    st.set_server_delete_question(c.question.as_str().into());
    st.set_server_delete_text(c.text.as_str().into());
    st.set_server_delete_button(c.button.as_str().into());
    st.set_server_delete_to_type(c.to_type.as_str().into());
    st.set_server_delete_choice(i as i32);
    s.picked = i;
}

fn close(w: &AppWindow) {
    SHEET_GEN.fetch_add(1, Ordering::SeqCst);
    *sheet() = None;
    w.global::<AppState>().set_server_delete_open(false);
}

/// Closes the sheet and offers Undo. Only once that is over is it sent, to
/// the servers it was confirmed for.
fn confirm(app: &AppRef, w: &AppWindow) {
    let job = sheet().as_mut().and_then(|s| (s.picked < s.choices.len()).then(|| s.choices.swap_remove(s.picked).job));
    let Some(job) = job else { return };
    close(w);
    let Some(client) = app.jf() else { return };
    let seerr = seerr();
    let number = SHEET_GEN.fetch_add(1, Ordering::SeqCst);
    {
        let mut going = going();
        if going.iter().any(|g| g.job.item_id == job.item_id) {
            drop(going);
            app.toast_info(format!("{} is being deleted already", job.name));
            return;
        }
        going.push(Going { number, job: job.clone(), sent: false });
    }
    app.toast_undo_beside(
        server_delete::offer_text(&job),
        Duration::from_secs(server_delete::UNDO_SECONDS.into()),
        move |_, _| over(number),
        move |app| {
            match going().iter_mut().find(|g| g.number == number) {
                Some(g) => g.sent = true,
                // Signed out meanwhile.
                None => return,
            }
            let limit = if app.quitting() { QUIT_LIMIT } else { Duration::MAX };
            let work = server_delete::carry_out(&client, seerr.as_ref(), &job);
            let ended = app.rt.block_on(async { tokio::time::timeout(limit, work).await });
            over(number);
            match ended {
                Ok(ended) => tell(app, job, ended),
                Err(_) => log::warn!("quit before the server had deleted everything"),
            }
        },
    );
}

fn over(number: u64) {
    going().retain(|g| g.number != number);
}

/// The account signs out, and with it goes the session that what waits for its
/// Undo would be deleted with: it stays, and that is said.
pub fn signed_out(app: &AppRef, w: &AppWindow) {
    close(w);
    let mut kept = Vec::new();
    going().retain(|g| {
        if !g.sent {
            kept.push(server_delete::kept_text(&g.job));
        }
        g.sent
    });
    for text in kept {
        app.toast_info(text);
    }
}

fn tell(app: &AppRef, job: Job, ended: Result<Done, String>) {
    // They would still have it as in the library. Also after an error: some of
    // it may be gone.
    crate::calendar::changed();
    crate::lists::match_changed();
    let app2 = app.clone();
    app.on_ui(move |w| {
        if app2.route() == Route::Lists {
            crate::lists::returned(&app2, w);
        }
    });
    match ended {
        Ok(done) => {
            app.toast(server_delete::done_text(&job, done), false);
            let app2 = app.clone();
            app.on_ui(move |w| {
                // Its own page has nothing left to show.
                let is_its = |r: &Route| matches!(r, Route::Details { id } | Route::EpisodePage { id } if *id == job.item_id);
                if done == Done::Gone {
                    app2.drop_gone(w, is_its);
                    if is_its(&app2.route()) {
                        w.global::<AppState>().invoke_back();
                        // Forward would open it again.
                        app2.drop_gone(w, is_its);
                    }
                }
                crate::library::server_moved(&app2);
            });
        }
        Err(message) => app.toast_with_action(message, ToastKind::Error, "Try again", move |app, w| {
            // Asks again: what is there may have changed.
            open(app, w, job.item_id.clone(), job.name.clone());
        }),
    }
}
