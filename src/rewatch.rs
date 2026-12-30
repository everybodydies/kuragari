//! Watching a finished title again, from the Rewatch button on its details
//! page: the button, and what [`kuragari_core::rewatch`] needs from this app.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use jellyfin::Item;
use kuragari_core::marking::change;
use kuragari_core::rewatch::{self as core, Host, Rewatches, Started};
use slint::{ComponentHandle, Model};

use crate::app::{App, AppRef, model};
use crate::downloads::Hold;
use crate::tracking::Seen;
use crate::{AppState, AppWindow, Opt};

pub use kuragari_core::rewatch::{Choice, Offer, Shown, choices};

static ACTIVE: Rewatches = Rewatches::new();

impl Host for App {
    fn store(&self) -> &store::Store {
        &self.store
    }

    fn rewatches(&self) -> &Rewatches {
        &ACTIVE
    }

    fn user_id(&self) -> Option<String> {
        Some(self.jf()?.session()?.user_id)
    }

    fn looks_elsewhere(&self) -> bool {
        crate::elsewhere::looks(self)
    }

    fn look_elsewhere(&self) {
        crate::elsewhere::look_now();
    }

    fn unwatched_here(self: &Arc<Self>, episodes: &[String]) {
        crate::elsewhere::marked(self, episodes, false);
    }

    fn unwatch_downloads(self: &Arc<Self>, episodes: &[String]) -> Vec<crate::downloads::Before> {
        crate::downloads::unwatch(self, episodes)
    }

    fn downloads_not_watched(self: &Arc<Self>, episodes: &[String]) {
        crate::downloads::not_watched(self, episodes);
    }

    fn downloads_rewatched(self: &Arc<Self>, was: &[crate::downloads::Before]) {
        crate::downloads::rewatched(self, was);
    }

    fn film_again(self: &Arc<Self>, id: &str) {
        crate::downloads::film_again(self, id);
    }

    fn check_downloads(self: &Arc<Self>) {
        crate::downloads::check_finished_soon();
    }
}

pub fn init(app: &AppRef, w: &AppWindow) {
    ACTIVE.load(&app.store);
    let app2 = app.clone();
    let ui = w.as_weak();
    w.global::<AppState>().on_rewatch(move |choice| {
        if let Some(w) = ui.upgrade() {
            start(&app2, &w, choice);
        }
    });
}

// ----- For the other modules ------------------------------------------------------

/// `item` was watched to the end: whether that was part of a rewatch.
pub fn finished(app: &AppRef, item: &Item) -> Option<Seen> {
    core::finished(&**app, item)
}

/// What [`finished`] would answer for each of `items` in turn.
pub fn would_finish(app: &AppRef, items: &[Item]) -> Vec<Option<Seen>> {
    core::would_finish(&**app, items)
}

/// Whether a title is being watched again.
pub fn is_active(app: &AppRef, id: &str) -> bool {
    core::is_active(&**app, id)
}

/// Episodes whose rewatch is still starting: not to be deleted.
pub fn starting() -> HashSet<String> {
    ACTIVE.starting()
}

/// What an open series shows of its rewatch, and the episode to go on with.
pub async fn shown(app: &AppRef, client: &jellyfin::Client, series: &str) -> Shown {
    core::shown(app, client, series).await
}

/// Whether playing `item` should ask to start a rewatch first.
pub async fn offer_at(app: &AppRef, client: &jellyfin::Client, item: &Item) -> Option<Offer> {
    core::offer(app, client, item, crate::prefs::get().simkl_rewatches).await
}

// ----- The button -----------------------------------------------------------------

thread_local! {
    /// What the button on the details page offers, by row (UI thread).
    static OFFERED: std::cell::RefCell<Vec<Choice>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Shows (or, with none, hides) the button on the details page.
pub fn offer(w: &AppWindow, choices: Vec<Choice>) {
    let rows: Vec<Opt> = choices
        .iter()
        .enumerate()
        .map(|(i, c)| Opt {
            label: c.name.as_str().into(),
            value: i as i32,
            detail: c.detail().into(),
            ..Opt::default()
        })
        .collect();
    OFFERED.set(choices);
    let st = w.global::<AppState>();
    // Unchanged on a reload: an open menu stays.
    if !st.get_rewatch_options().iter().eq(rows.iter().cloned()) {
        st.set_rewatch_options(model(rows));
    }
}

pub fn offer_film(w: &AppWindow) {
    offer(w, vec![Choice::film()]);
}

fn start(app: &AppRef, w: &AppWindow, choice: i32) {
    let Some(choice) = usize::try_from(choice).ok().and_then(|i| OFFERED.with_borrow(|o| o.get(i).cloned())) else {
        return;
    };
    let d = w.global::<AppState>().get_details();
    let id = d.id.to_string();
    let Some(client) = app.jf() else { return };
    if d.kind == "movie" {
        core::start_film(app, &id);
        w.global::<AppState>().invoke_play(d.id, false);
        return;
    }
    // One press is enough; a reload brings the button back if this fails.
    offer(w, Vec::new());
    start_show(app, client, id, d.title.to_string(), choice, |_, _, _| {});
}

/// Starts a show, or the season of `choice`, over and offers Undo. `done`
/// hears whether it worked; if not, the user has been told why.
pub fn start_show(
    app: &AppRef,
    client: jellyfin::Client,
    id: String,
    title: String,
    choice: Choice,
    done: impl FnOnce(&AppRef, &AppWindow, bool) + Send + 'static,
) {
    let season = choice.season.map(|season| (season, choice.name));
    let app2 = app.clone();
    let work = async move {
        kuragari_core::marking::later::none_left(&app2, &client, &id).await?;
        let _turn = crate::watched::ONE_AT_A_TIME.lock().await;
        // Nor are its episodes downloaded again while Undo is offered.
        let hold = crate::downloads::hold_marked(&app2, std::slice::from_ref(&id));
        let noted = crate::elsewhere::keep();
        let started = core::start(&app2, &client, &id, season).await?;
        Ok((id, started, noted, client, hold))
    };
    app.spawn(until_exit(app, work), {
        let app = app.clone();
        move |w, result| {
            let worked = result.is_ok();
            match result {
                Ok((id, started, noted, client, hold)) => {
                    // Either Undo is pressed or its offer ends.
                    let hold = Arc::new(Mutex::new(Some(hold)));
                    let left = hold.clone();
                    let take = |h: &Mutex<Option<Hold>>| h.lock().unwrap_or_else(PoisonError::into_inner).take();
                    app.toast_undo(
                        started.message(&title, crate::downloads::rule(&id).sync > 0),
                        crate::app::UNDO_DELETE,
                        move |app, _| undo(app, client, started, noted, take(&hold)),
                        move |_| drop(take(&left)),
                    );
                }
                Err(e) => crate::library::report(&app, w, "Couldn't start the rewatch", &e),
            }
            crate::favourites::mark_home_behind();
            crate::library::refresh_current(&app, w);
            done(&app, w, worked);
        }
    });
}

/// Undo: every episode is as it was. If that fails the rewatch goes on.
/// `client`: who started it.
fn undo(app: &AppRef, client: jellyfin::Client, started: Started, noted: crate::elsewhere::Kept, hold: Option<Hold>) {
    if !crate::watched::still_signed_in(app, &client) {
        return;
    }
    let app2 = app.clone();
    let work = async move {
        let _hold = hold;
        let turn = crate::watched::ONE_AT_A_TIME.lock().await;
        change::undo_rewatch(&app2, &client, &started, &noted, turn).await
    };
    app.spawn(until_exit(app, work), {
        let app = app.clone();
        move |w, result: jellyfin::Result<()>| {
            if let Err(e) = result {
                crate::library::report(&app, w, "Couldn't undo that", &e);
            }
            crate::favourites::mark_home_behind();
            crate::library::refresh_current(&app, w);
        }
    });
}

/// Runs `work`, which changes watched marks, so that quitting waits for it:
/// a show isn't left half watched. Nor does [`crate::elsewhere`] look at it
/// halfway, or before its Undo is over.
pub(crate) fn until_exit<T: Send + 'static>(
    app: &AppRef,
    work: impl Future<Output = jellyfin::Result<T>> + Send + 'static,
) -> impl Future<Output = jellyfin::Result<T>> + Send + 'static {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let changing = crate::elsewhere::changing();
    app.keep_until_exit(app.rt.spawn(async move {
        let result = work.await;
        drop(changing);
        let _ = tx.send(result);
    }));
    async move { rx.await.unwrap_or_else(|_| Err(jellyfin::Error::Playback("it was interrupted".into()))) }
}
