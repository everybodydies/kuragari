//! What Home leads to, asked for before it is opened, so it opens whole
//! instead of filling up: the pages behind the banner, the first page of
//! each library, the Calendar and My list. Not over cellular.
//!
//! What is kept of the server is as old as Home itself. A page takes it once,
//! and whatever this app changes since makes it useless. The Calendar and My
//! list keep and refresh what they have by themselves: they only start sooner.

use std::collections::HashMap;
use std::time::Instant;

use kuragari_core::again::noting;

use super::*;

/// Another device may have watched on since.
const GOOD_FOR: Duration = Duration::from_secs(5 * 60);
/// Stills to load of a season: about what shows of it without scrolling.
const STILLS: usize = 8;
/// Posters to load of a library, about a screen of them.
const POSTERS: usize = 24;
/// The libraries whose posters are loaded: they stay in memory, which has
/// room for more than Home and these, but not for any number.
const WITH_POSTERS: usize = 3;

/// When something was asked for, and by whom.
#[derive(Clone, PartialEq)]
struct Moment {
    token: Option<String>,
    changes: u64,
}

impl Moment {
    fn now(client: &Client) -> Self {
        Moment { token: client.session().map(|s| s.access_token), changes: client.changes() }
    }
}

struct Kept<T> {
    asked: Moment,
    at: Instant,
    page: T,
}

/// By the id the page is opened with.
struct Shelf<T>(HashMap<String, Kept<T>>);

impl<T> Shelf<T> {
    fn tidy(&mut self, now: &Moment) {
        self.0.retain(|_, k| k.asked == *now && k.at.elapsed() < GOOD_FOR);
    }

    fn has(&mut self, id: &str, now: &Moment) -> bool {
        self.tidy(now);
        self.0.contains_key(id)
    }

    fn take(&mut self, id: &str, now: &Moment) -> Option<T> {
        self.tidy(now);
        self.0.remove(id).map(|k| k.page)
    }
}

static PAGES: std::sync::LazyLock<Mutex<Shelf<DetailsData>>> = std::sync::LazyLock::new(|| Mutex::new(Shelf(HashMap::new())));
/// With what each was asked for.
static GRIDS: std::sync::LazyLock<Mutex<Shelf<(PageAsk, GridPage)>>> = std::sync::LazyLock::new(|| Mutex::new(Shelf(HashMap::new())));
static TURN: AtomicU64 = AtomicU64::new(0);

fn pages() -> std::sync::MutexGuard<'static, Shelf<DetailsData>> {
    PAGES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The page of `id`, if it is there and still true.
pub(super) fn take(client: &Client, id: &str) -> Option<DetailsData> {
    pages().take(id, &Moment::now(client))
}

fn grids() -> std::sync::MutexGuard<'static, Shelf<(PageAsk, GridPage)>> {
    GRIDS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The first page of the library `id`, if it is there, still true and what
/// is asked for: its filters may have changed.
pub(super) fn take_grid(client: &Client, id: &str, ask: &PageAsk) -> Option<GridPage> {
    grids().take(id, &Moment::now(client)).filter(|(asked, _)| asked == ask).map(|(_, page)| page)
}

/// Something changed that only this computer knows of.
pub(crate) fn forget() {
    next_gen(&TURN);
    pages().0.clear();
    grids().0.clear();
}

/// Home was loaded: its pages from before are as old as it was.
pub(super) fn renew(app: &AppRef, w: &AppWindow) {
    forget();
    load(app, w);
}

/// Asks for what isn't there, one after the other, with the pictures: the
/// pages of the banner's titles first.
pub(super) fn load(app: &AppRef, w: &AppWindow) {
    let turn = next_gen(&TURN);
    let st = w.global::<AppState>();
    let Some(client) = app.jf().filter(|_| !st.get_offline()) else { return };
    let banner = crate::prefs::get().show_hero;
    let ids: Vec<String> = st.get_heroes().iter().filter(|_| banner).map(|h| h.id.to_string()).collect();
    let libraries: Vec<(String, PageAsk)> =
        st.get_libraries().iter().filter_map(|l| Some((l.id.to_string(), PageAsk::first_of(app, w, &l.id)?))).collect();
    let app2 = app.clone();
    app.rt.spawn(async move {
        let link = crate::downloads::link().await;
        if matches!(link, Some(netcost::Link::Cellular | netcost::Link::Offline)) {
            return;
        }
        for id in ids {
            let asked = Moment::now(&client);
            if !is_current(&TURN, turn) {
                return;
            }
            if pages().has(&id, &asked) {
                continue;
            }
            // A page that can't be had, or only in part, says so and asks
            // again once it is opened.
            let (Ok(mut page), None) = noting(fetch_details(&app2, &client, &id, false)).await else { continue };
            if let Some(season) = page.seasons.get(page.initial_season) {
                let specials = crate::watched::specials_in(&page.season_marks, &season.id);
                page.episodes = fetch_episodes(&app2, &client, &page.item.id, &season.id, specials).await.ok();
            }
            let start = page.target.as_ref().or(page.next_up.as_ref().map(|e| &e.id));
            let stills = page.episodes.iter().flat_map(|all| {
                let at = all.iter().position(|e| Some(&e.id) == start).unwrap_or(0);
                all.iter().skip(at.saturating_sub(1)).take(STILLS).filter_map(|e| e.thumb_url.clone())
            });
            let pictures: Vec<String> = page.backdrop_url.iter().chain(&page.poster_url).cloned().chain(stills).collect();
            {
                // Looked at with the shelf held, as `forget` moves the turn
                // on before it clears.
                let mut shelf = pages();
                if !is_current(&TURN, turn) {
                    return;
                }
                shelf.0.insert(id, Kept { asked, at: Instant::now(), page });
            }
            draw(&app2, pictures);
        }
        for (i, (id, ask)) in libraries.into_iter().enumerate() {
            let asked = Moment::now(&client);
            if !is_current(&TURN, turn) {
                return;
            }
            if grids().has(&id, &asked) {
                continue;
            }
            let (Ok(page), None) = noting(ask.clone().read(&client, || is_current(&TURN, turn))).await else { continue };
            let pictures = if i < WITH_POSTERS { page.cards.iter().take(POSTERS).filter_map(|c| c.image_url.clone()).collect() } else { Vec::new() };
            {
                let mut shelf = grids();
                if !is_current(&TURN, turn) {
                    return;
                }
                shelf.0.insert(id, Kept { asked, at: Instant::now(), page: (ask, page) });
            }
            draw(&app2, pictures);
        }
        let app3 = app2.clone();
        app2.on_ui(move |w| {
            if is_current(&TURN, turn) {
                crate::calendar::load_ahead(&app3, w);
                crate::lists::load_ahead(&app3, w);
            }
        });
    });
}

/// Loads `pictures` into memory.
fn draw(app: &AppRef, pictures: Vec<String>) {
    let images = app.images.clone();
    let _ = slint::invoke_from_event_loop(move || pictures.into_iter().for_each(|url| images.load(url, |_| {})));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(token: &str, changes: u64) -> Moment {
        Moment { token: Some(token.into()), changes }
    }

    fn shelf(at: Instant) -> Shelf<u8> {
        Shelf(HashMap::from([("show".to_owned(), Kept { asked: moment("mika", 3), at, page: 7 })]))
    }

    #[test]
    fn a_page_is_taken_once() {
        let mut s = shelf(Instant::now());
        assert!(s.has("show", &moment("mika", 3)));
        assert_eq!(s.take("show", &moment("mika", 3)), Some(7));
        assert_eq!(s.take("show", &moment("mika", 3)), None);
    }

    #[test]
    fn a_change_another_account_and_time_make_it_useless() {
        assert_eq!(shelf(Instant::now()).take("show", &moment("mika", 4)), None);
        assert_eq!(shelf(Instant::now()).take("show", &moment("oriole", 3)), None);
        // A computer that just started has no instant that old.
        if let Some(old) = Instant::now().checked_sub(GOOD_FOR) {
            assert_eq!(shelf(old).take("show", &moment("mika", 3)), None);
        }
    }
}
