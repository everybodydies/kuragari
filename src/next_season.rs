//! The offer to request a show's next season while the current one is watched.
//!
//! When to ask and for what is `kuragari_core::next_season`'s work. The
//! question is on the up-next card (ui/player.slint) and, if nobody answered
//! it there, on a card of its own once the player has closed
//! (ui/next-season-card.slint).

use std::sync::{Arc, Mutex};

use jellyfin::ImageType;
use kuragari_core::next_season::{self as core, How, Next, NextSeasons, Rule};
use slint::ComponentHandle;

use crate::app::{App, AppRef};
use crate::{AppState, AppWindow};

/// Width of the poster on the card (shown at 56 px, sharp on HiDPI).
const POSTER_W: u32 = 200;

static NEXT: NextSeasons = NextSeasons::new();
/// What the two places ask about, which is what an answer is to.
static OVER_THE_END: Mutex<Option<Next>> = Mutex::new(None);
static ON_THE_PAGE: Mutex<Option<Next>> = Mutex::new(None);

impl core::Host for App {
    fn next_seasons(&self) -> &NextSeasons {
        &NEXT
    }

    fn server(&self) -> Option<jellyfin::Client> {
        self.jf()
    }

    fn next_season_rule(&self) -> Rule {
        let p = crate::prefs::get();
        Rule { how: How::from(p.request_next_season), before: p.request_next_season_before }
    }

    fn next_season_changed(self: &Arc<Self>) {
        let app = self.clone();
        self.on_ui(move |w| {
            show_on_the_page(&app, w);
            crate::player::show_next_season(&app, w);
        });
    }

    fn request_next_season(self: &Arc<Self>, next: Next) {
        // At once if it can: quitting ends an episode too, and waits for no
        // other turn.
        match self.ui.upgrade() {
            Some(w) => crate::requests::request_season(self, &w, next),
            None => {
                let app = self.clone();
                self.on_ui(move |w| crate::requests::request_season(&app, w, next));
            }
        }
    }
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let app2 = app.clone();
    st.on_up_next_answer(move |yes| answer(&app2, &OVER_THE_END, yes));
    let app2 = app.clone();
    st.on_next_season_answer(move |yes| answer(&app2, &ON_THE_PAGE, yes));
    let app = app.clone();
    st.on_next_season_left_open(move || {
        let asked = ON_THE_PAGE.lock().ok().and_then(|n| n.clone());
        if let Some(next) = asked {
            core::left_open(&app, next.tmdb_id, next.season);
        }
    });
}

fn answer(app: &AppRef, place: &Mutex<Option<Next>>, yes: bool) {
    let asked = place.lock().ok().and_then(|mut n| n.take());
    if let Some(next) = asked {
        core::answer(app, next.tmdb_id, next.season, yes);
    }
}

/// The question on the up-next card over the end of `episode`, if there is
/// one.
pub fn show_over_the_end(app: &AppRef, w: &AppWindow, episode: &str) {
    set_over_the_end(w, core::over_the_end(&**app, episode));
}

/// The up-next card has gone.
pub fn leave_the_end(w: &AppWindow) {
    set_over_the_end(w, None);
}

fn set_over_the_end(w: &AppWindow, next: Option<Next>) {
    w.global::<AppState>().set_up_next_season(next.as_ref().map_or(0, |n| n.season as i32));
    if let Ok(mut place) = OVER_THE_END.lock() {
        *place = next;
    }
}

fn show_on_the_page(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let next = core::on_the_page(&**app);
    st.set_next_season_open(next.is_some());
    let Ok(mut place) = ON_THE_PAGE.lock() else { return };
    if *place == next {
        return;
    }
    place.clone_from(&next);
    drop(place);
    let Some(next) = next else { return };
    st.set_next_season_title(format!("Request season {} of {}?", next.season, next.show).into());
    st.set_next_season_what(next.what().into());
    st.set_next_season_has_poster(false);
    let Some((tag, jf)) = next.poster.as_deref().zip(app.jf()) else { return };
    let url = jf.image_url(&next.series_id, ImageType::Primary, Some(POSTER_W), Some(tag));
    let ui = app.ui.clone();
    app.images.load(url, move |img| {
        let still = ON_THE_PAGE.lock().is_ok_and(|n| n.as_ref() == Some(&next));
        if let (true, Some(w)) = (still, ui.upgrade()) {
            let st = w.global::<AppState>();
            st.set_next_season_poster(img);
            st.set_next_season_has_poster(true);
        }
    });
}
