//! Jellyfin screens: sign-in, home, library grid, details, search, and the
//! Jellyfin part of Settings.
//!
//! Network results come back as plain `Send` data (`CardData`, ...) and are
//! turned into Slint structs on the UI thread. Images start empty and are
//! filled in by id when they arrive.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jellyfin::{
    Client, ImageType, Item, ItemKind, ItemsQuery,
};
use kuragari_core::address::{is_local_address, without_login};
pub(crate) use kuragari_core::browse::collection_kind;
use kuragari_core::browse::favourites_query;
pub(crate) use kuragari_core::cards::*;
pub(crate) use kuragari_core::details::*;
pub(crate) use kuragari_core::errors::*;
pub(crate) use kuragari_core::marking::join_all as futures_join_all;
use kuragari_core::home::{is_media_library, next_up_beside};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::app::{AppRef, Route, model, sync_model, update_rows};
use crate::home_rows;
use crate::late::{self, About};
use crate::filters::{self, LibraryShape, Menu, Saved};
use crate::{AppState, AppWindow, Card, Details, Episode, FilterToken, Hero, HomeRow, Library, QuickConnectStage, Season};

mod account;
mod ahead;
mod cards;
mod details;
mod errors;
mod grid;
mod home;
mod jump;
mod last_home;
mod navigation;
mod near;
pub(crate) mod posters;
mod search;
pub(crate) mod season;
mod stills;

pub(crate) use account::*;
pub(crate) use ahead::forget as forget_ahead;
pub(crate) use cards::*;
pub(crate) use details::*;
pub(crate) use errors::*;
pub(crate) use grid::*;
pub(crate) use home::*;
pub(crate) use navigation::*;
pub(crate) use search::*;

/// What error texts call the thing the app runs on.
pub(crate) const THIS_DEVICE: &str = "this computer";

/// What we remember about the signed-in account (the token is in the keychain).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Account {
    server_url: String,
    server_name: String,
    user_id: String,
    user_name: String,
    server_id: String,
}

/// State of the open library grid.
#[derive(Default)]
struct LibraryState {
    id: String,
    kinds: Vec<ItemKind>,
    next_index: u32,
    total: u32,
    loading: bool,
    /// The sort-and-filter menu, saved under `filters.library.<id>`.
    menu: Menu,
    shape: LibraryShape,
    /// How many the library holds with no filter on, once known.
    all_total: Option<u32>,
    /// The pick made last (group key, choice key), offered for removal
    /// when nothing matches.
    last_pick: Option<(String, String)>,
    /// The picks the grid shows: set when a first page loads. A change that
    /// fails to load puts the menu back to these, so the bar never describes
    /// results that aren't there.
    applied: Option<Saved>,
    /// The change that failed, which Try again applies again.
    attempted: Option<Saved>,
    /// Paging of the grid shown (next index, total) while a reload runs:
    /// put back if the reload fails, so the earlier results still page.
    shown_paging: Option<(u32, u32)>,
    /// The next first page brings this many titles: what a refresh by hand
    /// has on screen, so the place in it is kept.
    refresh_len: Option<u32>,
    /// The letter or end this is on its way to.
    jump: Option<jump::Jump>,
    /// A favourite was added while another page was on top of a grid of them.
    behind: bool,
    /// When its first page was last read.
    read_at: Option<Instant>,
    /// The next first page comes in behind the posters: they don't dim, and
    /// those already there don't arrive again.
    quiet: bool,
}

impl LibraryState {
    /// How many titles the grid on screen has, if it shows the menu's picks.
    /// While a reload runs only `shown_paging` still knows.
    fn shown_len(&self) -> Option<u32> {
        let shown = self.shown_paging.map_or(0, |(next, _)| next);
        self.applied.as_ref().is_some_and(|a| a.same_picks(&self.menu.save())).then(|| self.next_index.max(shown))
    }
}

/// Search's menu, the same for every query.
const SEARCH_FILTERS_KEY: &str = "filters.search";

/// Generation counters: a response is only applied if no newer request of
/// the same kind started meanwhile.
#[derive(Default)]
struct Generations {
    home: AtomicU64,
    library: AtomicU64,
    jump: AtomicU64,
    details: AtomicU64,
    episodes: AtomicU64,
    search: AtomicU64,
    libraries: AtomicU64,
    /// Sign-in attempts; Cancel and signing out make the one in flight stale.
    signin: AtomicU64,
}

impl Generations {
    /// Makes every request in flight stale, e.g. on sign-out.
    fn bump_all(&self) {
        for counter in [&self.home, &self.library, &self.jump, &self.details, &self.episodes, &self.search, &self.libraries, &self.signin] {
            next_gen(counter);
        }
    }
}

static LIBRARY: Mutex<Option<LibraryState>> = Mutex::new(None);
/// Search's menu; rebuilt when Seerr is turned on or off.
static SEARCH: Mutex<Option<Menu>> = Mutex::new(None);
static GEN: std::sync::LazyLock<Generations> = std::sync::LazyLock::new(Generations::default);

thread_local! {
    /// The season the series on Details opens at (its next episode's).
    static OPENS_AT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

fn next_gen(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::SeqCst) + 1
}

fn is_current(counter: &AtomicU64, generation: u64) -> bool {
    counter.load(Ordering::SeqCst) == generation
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();

    macro_rules! on {
        ($setter:ident, |$app:ident, $w:ident $(, $arg:ident)*| $body:expr) => {{
            let a = app.clone();
            st.$setter(move |$($arg),*| {
                let $app = &a;
                let Some($w) = a.ui.upgrade() else { return };
                let $w = &$w;
                $body
            });
        }};
    }

    on!(on_sign_in, |app, w, url, user, pass| sign_in(
        app,
        w,
        url.to_string(),
        Way::Password { user: user.trim().to_string(), pass: pass.to_string() }
    ));
    on!(on_quick_connect_start, |app, w, url| sign_in(app, w, url.to_string(), Way::QuickConnect));
    on!(on_signin_cancel, |_app, w| {
        next_gen(&GEN.signin);
        let st = w.global::<AppState>();
        st.set_signin_busy(false);
        st.set_quick_connect(QuickConnectStage::None);
    });
    on!(on_sign_out, |app, w| sign_out(app, w));
    on!(on_back, |app, w| go_back(app, w));
    on!(on_forward, |app, w| go_forward(app, w));
    on!(on_go_home, |app, w| {
        app.choose(w, Route::Home);
        load_home(app, w);
    });
    on!(on_go_search, |app, w| go_search(app, w));
    on!(on_go_settings, |app, w| app.choose(w, Route::Settings));
    on!(on_refresh_home, |app, w| {
        kuragari_core::followed::ask_again();
        late::asked(About::Home);
        late::asked(About::HomeSeerr);
        load_home(app, w)
    });
    on!(on_retry_discover, |app, w| {
        late::asked(About::HomeSeerr);
        crate::discover::load(app, w, true)
    });
    on!(on_open_library, |app, w, id| {
        let name = library_name(w, &id);
        visit_library(app, w, id.to_string(), name);
    });
    {
        let app = app.clone();
        st.on_library_known(move |id| app.ui.upgrade().is_some_and(|w| grid::is_known(&app, &w, &id)));
    }
    st.on_tags_fit(|tokens, width| crate::filters::tags_fit(&tokens, width));
    on!(on_filter_toggled, |app, w, screen, g, c| {
        filter_changed(app, w, &screen, |m| m.toggle(g.max(0) as usize, c.max(0) as usize))
    });
    on!(on_filter_direction, |app, w, screen, g, d| {
        filter_changed(app, w, &screen, |m| m.set_direction(g.max(0) as usize, d))
    });
    on!(on_filter_reset, |app, w, screen| filter_changed(app, w, &screen, Menu::reset));
    on!(on_library_load_more, |app, w| load_library_page(app, w, false));
    {
        let a = app.clone();
        st.on_library_letter(move |key, repeat| {
            let Some(w) = a.ui.upgrade() else { return false };
            jump::pressed(&a, &w, &key, repeat)
        });
    }
    on!(on_library_to_end, |app, w| jump::to_end(app, w));
    on!(on_library_letter_cancel, |_app, w| jump::cancel(w));
    on!(on_library_view, |app, w, first, last| posters::view_changed(app, w, posters::Grid::Library, first, last));
    on!(on_episodes_view, |app, w, first, last| stills::view_changed(app, w, first, last));
    on!(on_search_retry, |app, w| {
        let text = w.global::<AppState>().get_search_text().to_string();
        search(app, w, text);
        crate::lists::retry_services(app, w);
    });
    on!(on_library_refresh, |app, w| {
        // One already on its way will do.
        let st = w.global::<AppState>();
        if !st.get_library_loading() && !st.get_library_refreshing() {
            late::asked(About::Grid);
            refresh_library(app, w);
        }
    });
    on!(on_page_refresh, |app, w| navigation::reload_page(app, w));
    on!(on_open_neighbour, |app, w, id| open_neighbour(app, w, id.to_string()));
    on!(on_library_retry, |app, w| {
        // Nothing shown yet: start over; otherwise fetch the page that failed.
        let st = w.global::<AppState>();
        let first = st.get_library_items().row_count() == 0 || st.get_library_stale();
        if first {
            // A change that failed was taken back: try that change again.
            let again = LIBRARY.lock().ok().and_then(|mut g| {
                let lib = g.as_mut()?;
                let saved = lib.attempted.take()?;
                lib.menu.restore(&saved);
                Some((lib.id.clone(), lib.menu.clone(), lib.last_pick.clone()))
            });
            if let Some((id, menu, last)) = again {
                show_library_menu(w, &menu, false, last.as_ref());
                save_filters(app, &library_filters_key(&id), &menu);
            }
            refresh_library(app, w);
        } else {
            load_library_page(app, w, false);
        }
    });
    on!(on_open_item, |app, w, id, kind| open_item(
        app,
        w,
        id.to_string(),
        kind.to_string()
    ));
    on!(on_open_page, |app, w, id, kind| open_page(app, w, id.to_string(), kind.to_string()));
    on!(on_select_season, |app, w, index| select_season(app, w, index));
    on!(on_details_retry, |app, w| {
        let st = w.global::<AppState>();
        let id = st.get_details().id.to_string();
        if let Some(id) = crate::lists::anilist_id(&id) {
            crate::lists::start_anime(app, w, id);
        } else if crate::titles::is_page(&id) {
            crate::titles::start(app, w, &id);
        // No client yet (signed out, switching servers): keeps the page as it is.
        } else if !id.is_empty() {
            let kind = st.get_details().kind.to_string();
            start_details(app, w, id, &kind);
        }
    });
    on!(on_toggle_played, |app, w, id| toggle_played(app, w, id.to_string()));
    on!(on_search, |app, w, text| search(app, w, text.to_string()));
    on!(on_search_went_offline, |app, w| search_went_offline(app, w));
    on!(on_search_remember, |app, w, text| {
        update_recent_searches(app, w, |list| kuragari_core::recent::remember(list, &text))
    });
    on!(on_search_forget, |app, w, text| {
        update_recent_searches(app, w, |list| list.retain(|q| q != text.as_str()))
    });
}

#[cfg(test)]
mod tests;
