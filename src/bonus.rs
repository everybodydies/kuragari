//! The details page's trailer button and its row "Extras": the desktop's side
//! of `kuragari_core::bonus`. Filled by `extras.rs`, like the page's other
//! sections.

use jellyfin::{Client, Item};
use kuragari_core::again::noting;
use kuragari_core::bonus::{self, Trailer};
use slint::{ComponentHandle, Model};

use crate::again::{self, Part};
use crate::app::{AppRef, model};
use crate::extras::is_current;
use crate::library::{CardData, ToCard, load_card_images, report};
use crate::{AppState, AppWindow, Card};

/// `AppState.trailer` for one on the server; a link is there as it is.
const FILE: &str = "file";

pub fn init(app: &AppRef, w: &AppWindow) {
    let app = app.clone();
    w.global::<AppState>().on_play_trailer(move || {
        let Some(w) = app.ui.upgrade() else { return };
        play_trailer(&app, &w);
    });
}

pub fn clear(w: &AppWindow) {
    let st = w.global::<AppState>();
    st.set_trailer(Default::default());
    st.set_extra_videos(model(Vec::new()));
}

/// The button is there at once; the row when the server has answered.
pub fn load(app: &AppRef, w: &AppWindow, generation: u64, client: Client, item: Item) {
    w.global::<AppState>().set_trailer(match bonus::trailer(&item) {
        Some(Trailer::File) => FILE.into(),
        Some(Trailer::Link(url)) => url.into(),
        None => Default::default(),
    });
    load_row(app, generation, client, item);
}

fn load_row(app: &AppRef, generation: u64, client: Client, item: Item) {
    again::begin(app, Part::Bonus);
    let app2 = app.clone();
    let (client2, item2) = (client.clone(), item.clone());
    app.spawn(noting(async move { bonus::extras(&client2, &item2).await }), move |w, (cards, missed)| {
        if !is_current(generation, w, &item.id) {
            return;
        }
        let st = w.global::<AppState>();
        let shown = st.get_extra_videos();
        let mut rows: Vec<Card> = cards.iter().map(CardData::to_card).collect();
        if missed.is_some() {
            rows = bonus::with_shown(rows, &shown.iter().collect::<Vec<_>>(), |c| &c.id);
        }
        crate::lists::set_cards(&shown, rows, |new| st.set_extra_videos(new));
        load_card_images(&app2, &cards, |w| vec![w.global::<AppState>().get_extra_videos()]);
        again::settle(&app2, Part::Bonus, missed, move |app, w| {
            if is_current(generation, w, &item.id) {
                load_row(app, generation, client.clone(), item.clone());
            }
        });
    });
}

fn play_trailer(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    let trailer = st.get_trailer();
    if trailer != FILE {
        return crate::open_url(app, &trailer);
    }
    let Some(client) = app.jf() else { return };
    let id = st.get_details().id.to_string();
    let (app2, asked) = (app.clone(), id.clone());
    app.spawn(async move { bonus::trailer_file(&client, &asked).await }, move |w, found| {
        let st = w.global::<AppState>();
        // Another page, or something else plays by now.
        if st.get_details().id != id.as_str() || st.get_screen() != crate::Screen::Details {
            return;
        }
        match found {
            Ok(Some(trailer)) => st.invoke_play(trailer.into(), false),
            Ok(None) => app2.toast("The trailer is no longer on the server", true),
            Err(e) => report(&app2, w, "Couldn't play the trailer", &e),
        }
    });
}
