//! The Rate button and sheet (ui/rate-sheet.slint) of the details page and
//! of a downloaded show's page. Each page keeps its own title and targets.
//!
//! [`load`] runs when a movie or series opens and when another season is
//! picked: it asks [`tracking::rating_targets`] where a rating can go
//! (Simkl: the movie or whole show; AniList: the movie or the picked
//! season's entry) and what the score is now, then shows the button. The
//! sheet sends through the tracker queue, so a rating made offline waits
//! and goes out with the other updates.
//!
//! [`offer`] runs when something has been watched to the end: a movie or
//! season that isn't rated yet gets the offer card (ui/rate-offer.slint),
//! which opens the same sheet.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use jellyfin::{ImageType, Item, ItemKind};
use kuragari_core::messages::MessageGroup;
use kuragari_core::rating_offer::{self, Offer, unrated};
use slint::{ComponentHandle, Model, ModelExt};
use trackers::simkl::Catalog;

use crate::app::{AppRef, model};
use crate::lists::EntryId;
use crate::tracking::{self, RatingTarget, Season};
use crate::{AppState, AppWindow, RateTarget};

/// How long a downloaded season waits for the server's episode list.
const LIST_WAIT: Duration = Duration::from_secs(4);

/// Width of the offer card's poster (shown at 56 px, sharp on HiDPI).
const OFFER_POSTER_W: u32 = 168;

/// What a rating can be made from: a page with a Rate button, or the offer
/// card for what was just finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Details,
    Finished,
}

impl Page {
    const ALL: [Page; 2] = [Page::Details, Page::Finished];

    /// Whether the page still shows `id`.
    fn shows(self, st: &AppState, id: &str) -> bool {
        match self {
            Page::Details => st.get_details().id == id,
            // Its title changes with the offer itself.
            Page::Finished => true,
        }
    }

    fn set_button(self, st: &AppState, available: bool, score: i32) {
        match self {
            Page::Details => {
                st.set_rate_available(available);
                st.set_rate_current(score);
            }
            Page::Finished => st.set_rate_offer_ready(available),
        }
    }
}

/// The title on the page and where its rating can go.
struct Open {
    item: Item,
    season_id: Option<String>,
    targets: Vec<RatingTarget>,
}

/// By [`Page`].
static OPEN: Mutex<[Option<Open>; 2]> = Mutex::new([None, None]);
static GEN: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
/// The one the sheet was opened from.
static SHEET: Mutex<Page> = Mutex::new(Page::Details);

/// Counts the offers looked up, so a slow one can't replace a later one's.
static OFFERS: AtomicU64 = AtomicU64::new(0);
/// The count of the newest offer that came back with something.
static NEWEST_OFFER: AtomicU64 = AtomicU64::new(0);
/// An offer that came while the sheet was open for the one before it: it
/// waits for the sheet to close, which still rates that one.
static NEXT_OFFER: Mutex<Option<(Open, String)>> = Mutex::new(None);

fn next_offer() -> std::sync::MutexGuard<'static, Option<(Open, String)>> {
    NEXT_OFFER.lock().unwrap_or_else(|e| e.into_inner())
}

fn sheet_page() -> Page {
    *SHEET.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn init(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    {
        let app = app.clone();
        st.on_rate_open(move || {
            if let Some(w) = app.ui.upgrade() {
                load_entry(&app, &w);
                open_sheet(&w, Page::Details, None);
            }
        });
    }
    st.on_pills_score(|lines| {
        // Asked for from a binding: it is asked again when a line changes.
        lines.model_tracker().track_row_count_changes();
        let lines: Vec<_> = (0..lines.row_count()).filter_map(|i| lines.row_data_tracked(i)).collect();
        entry_score(&lines, crate::tracking::can_rate())
    });
    {
        let ui = app.ui.clone();
        st.on_rate_offer_pick(move |score| {
            if let Some(w) = ui.upgrade() {
                open_sheet(&w, Page::Finished, Some(score));
            }
        });
    }
    {
        let ui = app.ui.clone();
        st.on_rate_offer_dismiss(move || {
            if let Some(w) = ui.upgrade() {
                dismiss_offer(&w);
            }
        });
    }
    {
        let ui = app.ui.clone();
        st.on_rate_toggle(move |i| {
            let Some(w) = ui.upgrade() else { return };
            let rows = w.global::<AppState>().get_rate_targets();
            if let Some(mut r) = rows.row_data(i.max(0) as usize) {
                r.selected = !r.selected;
                rows.set_row_data(i as usize, r);
            }
        });
    }
    {
        let app = app.clone();
        st.on_rate_close(move || {
            if let Some(w) = app.ui.upgrade() {
                w.global::<AppState>().set_rate_sheet_open(false);
                show_waiting_offer(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_rate_submit(move || {
            let Some(w) = app.ui.upgrade() else { return };
            let score = w.global::<AppState>().get_rate_score();
            let score = u8::try_from(score).ok().filter(|s| (1..=100).contains(s));
            if score.is_some() {
                send(&app, &w, score);
                show_waiting_offer(&app, &w);
            }
        });
    }
    {
        let app = app.clone();
        st.on_rate_clear(move || {
            if let Some(w) = app.ui.upgrade() {
                send(&app, &w, None);
                show_waiting_offer(&app, &w);
            }
        });
    }
}

/// Hides the button until [`load`] knows more. For [`Page::Finished`]:
/// drops every offer, also those still being looked up (the account changed).
pub fn clear(w: &AppWindow, page: Page) {
    GEN[page as usize].fetch_add(1, Ordering::SeqCst);
    if let Ok(mut o) = OPEN.lock() {
        o[page as usize] = None;
    }
    if page == Page::Finished {
        *next_offer() = None;
    }
    let st = w.global::<AppState>();
    page.set_button(&st, false, 0);
    if sheet_page() == page {
        st.set_rate_sheet_open(false);
    }
}

/// The match of the title on the details page was corrected: its targets are
/// the old entry's. The title stays open, so a season picked before [`load`]
/// answers is still looked up. An offer to rate it goes, being about the old
/// entry too.
pub fn match_changed(w: &AppWindow, id: &str) {
    if let Ok(mut o) = OPEN.lock()
        && let Some(open) = o[Page::Details as usize].as_mut()
    {
        open.targets.clear();
    }
    Page::Details.set_button(&w.global::<AppState>(), false, 0);
    let offered = OPEN.lock().is_ok_and(|o| o[Page::Finished as usize].as_ref().is_some_and(|o| o.item.id == id))
        || next_offer().as_ref().is_some_and(|(o, _)| o.item.id == id);
    if offered {
        clear(w, Page::Finished);
    } else {
        // One still being looked up may be about it.
        GEN[Page::Finished as usize].fetch_add(1, Ordering::SeqCst);
    }
}

/// Looks up where `item` (a movie or series) can be rated. `season_id`:
/// the season picked on a series page. `first`: an episode of it to go by
/// when the server can't list them.
pub fn load(app: &AppRef, w: &AppWindow, page: Page, item: &Item, season_id: Option<String>, first: Option<Item>) {
    if !matches!(item.kind, ItemKind::Movie | ItemKind::Series) {
        clear(w, page);
        return;
    }
    let generation = GEN[page as usize].fetch_add(1, Ordering::SeqCst) + 1;
    let same_title = OPEN.lock().ok().and_then(|o| o[page as usize].as_ref().map(|o| o.item.id == item.id)).unwrap_or(false);
    if !same_title {
        // A season change keeps the button (Simkl's score doesn't change).
        page.set_button(&w.global::<AppState>(), false, 0);
        // Known from here on, so another season can be picked meanwhile.
        if page == Page::Details
            && let Ok(mut o) = OPEN.lock()
        {
            o[page as usize] = Some(Open { item: item.clone(), season_id: season_id.clone(), targets: Vec::new() });
        }
    } else if let Ok(mut o) = OPEN.lock()
        && let Some(open) = o[page as usize].as_mut().filter(|o| o.season_id != season_id)
    {
        open.season_id.clone_from(&season_id);
        // Until the new season's entry is known, never offer the last one's.
        // The button stays, so it doesn't blink: the server answers soon, and
        // its sheet fills in then.
        let st = w.global::<AppState>();
        let away = st.get_details_saved() || st.get_offline();
        // Without any, that is already so from the season picked before.
        let stays = !away && st.get_rate_available() && (open.targets.is_empty() || open.targets.iter().any(|t| t.anilist_media().is_some()));
        open.targets.retain(|t| !t.one_season());
        let score = if stays { st.get_rate_current() } else { shown_score(&open.targets) };
        page.set_button(&st, stays || !open.targets.is_empty(), score);
        if st.get_rate_sheet_open() && sheet_page() == page {
            st.set_rate_targets(model(rows(&open.targets)));
        }
    }
    // With the server away there is nothing to wait for.
    let ask = first.is_none() || !w.global::<AppState>().get_offline();
    let app2 = app.clone();
    let item = item.clone();
    app.spawn(
        async move {
            let unknown = |first: Option<Item>| {
                let season = match (&season_id, &first) {
                    (Some(id), Some(first)) => Season::unknown(&app2, &item.id, id, first),
                    _ => Season::Going,
                };
                (first, season)
            };
            let (first, season) = match (&season_id, app2.jf()) {
                (Some(season), Some(jf)) if ask && item.kind == ItemKind::Series => {
                    let eps = jf.episodes(&item.id, Some(season));
                    // An episode to go by needn't wait long for a better one.
                    let limit = if first.is_some() { LIST_WAIT } else { Duration::MAX };
                    match tokio::time::timeout(limit, eps).await {
                        Err(_) => unknown(first),
                        Ok(Ok(eps)) => {
                            let season = Season::of(&eps);
                            match Season::first_of(&eps) {
                                Some(e) => (Some(e.clone()), season),
                                // Nothing usable listed: by the one given.
                                None => unknown(first),
                            }
                        }
                        Ok(Err(e)) => {
                            log::info!("episodes for rating {}: {e}", item.name);
                            unknown(first)
                        }
                    }
                }
                _ => unknown(first),
            };
            let targets = tracking::rating_targets(&app2, &item, first.as_ref(), season).await;
            (item, season_id, targets)
        },
        move |w, (item, season_id, targets)| {
            if GEN[page as usize].load(Ordering::SeqCst) != generation || !page.shows(&w.global::<AppState>(), &item.id) {
                return;
            }
            show(w, page, item, season_id, targets);
        },
    );
}

/// Whether the details page is of a title the library lacks.
fn is_entry(st: &AppState) -> bool {
    matches!(st.get_details().kind.as_str(), "anime" | "title")
}

/// The score the Rate button of a title the library lacks shows, by its pills
/// (0: none). -1: no service has it.
fn entry_score(lines: &[crate::TrackerLine], can_rate: bool) -> i32 {
    if !can_rate || !lines.iter().any(|l| EntryId::parse(&l.id).is_some()) {
        return -1;
    }
    let of = |service: &str| {
        let line = lines.iter().find(|l| l.service == service && !l.id.is_empty())?;
        tracking::score_of_text(service, &line.score)
    };
    score_order().into_iter().find_map(of).map_or(0, i32::from)
}

/// For a title the library lacks: where a rating goes, by the pills on its
/// page. Known without asking anyone, so only when the sheet opens.
fn load_entry(app: &AppRef, w: &AppWindow) {
    let st = w.global::<AppState>();
    if !is_entry(&st) {
        return;
    }
    let known: Vec<_> = st
        .get_tracker_lines()
        .iter()
        .map(|l| tracking::EntryScore { entry: l.id.to_string(), scope: l.scope.to_string(), score: tracking::score_of_text(&l.service, &l.score) })
        .collect();
    let film = crate::titles::is_film(&st);
    let found = tracking::entry_targets(app, &st.get_details().title, film, &known);
    GEN[Page::Details as usize].fetch_add(1, Ordering::SeqCst);
    if let Ok(mut o) = OPEN.lock() {
        o[Page::Details as usize] = found.map(|(item, targets)| Open { item, season_id: None, targets });
    }
}

/// The page on `service` of the anime that the season picked on the details
/// page of `item_id` is there.
pub fn page_of_season(item_id: &str, service: &str) -> Option<String> {
    let open = OPEN.lock().ok()?;
    let page = open[Page::Details as usize].as_ref().filter(|o| o.item.id == item_id)?;
    page.targets.iter().filter_map(RatingTarget::anilist_media).find(|(on, _)| on.name() == service).map(|(on, id)| EntryId::AniList(id).page_on(on)).filter(|url| !url.is_empty())
}

/// Another season on the details page: reload the AniList part of the ratings.
/// `first`: as for [`load`].
pub fn season_changed(app: &AppRef, w: &AppWindow, season_id: String, first: Option<Item>) {
    let item = OPEN.lock().ok().and_then(|o| o[Page::Details as usize].as_ref().map(|o| o.item.clone()));
    if let Some(item) = item
        && item.kind == ItemKind::Series
        && w.global::<AppState>().get_details().id == item.id.as_str()
    {
        load(app, w, Page::Details, &item, Some(season_id), first);
    }
}

/// The score the button shows (1 to 100): Simkl's, else MyAnimeList's or
/// AniList's. On the 100-point scale AniList's first, as only that keeps more
/// than whole tens.
fn shown_score(targets: &[RatingTarget]) -> i32 {
    let of = |service: &str| targets.iter().filter(|t| t.service == service).find_map(|t| t.current);
    score_order().into_iter().find_map(of).map_or(0, i32::from)
}

fn score_order() -> [&'static str; 3] {
    let order = ["Simkl", "MyAnimeList", "AniList"];
    if crate::prefs::get().rating_scale == 100 { [order[2], order[1], order[0]] } else { order }
}

fn show(w: &AppWindow, page: Page, item: Item, season_id: Option<String>, targets: Vec<RatingTarget>) {
    let st = w.global::<AppState>();
    page.set_button(&st, !targets.is_empty(), shown_score(&targets));
    if st.get_rate_sheet_open() && sheet_page() == page {
        st.set_rate_targets(model(rows(&targets)));
        // Opened before these were known, and nothing was picked since.
        if st.get_rate_score() == 0 {
            st.set_rate_score(shown_score(&targets));
        }
    }
    if let Ok(mut o) = OPEN.lock() {
        o[page as usize] = Some(Open { item, season_id, targets });
    }
}

/// The list editor saved `score` for `media_id` on `own`: the Rate buttons and
/// the offer card follow.
pub fn anime_scored(w: &AppWindow, own: crate::tracking::Service, media_id: u64, score: Option<u8>) {
    scored(w, |t, _| {
        let ours = t.anilist_media() == Some((own, media_id));
        if ours {
            t.current = score;
            t.waiting = false;
        }
        ours
    });
}

/// The same for a title on Simkl.
pub(crate) fn simkl_scored(app: &AppRef, w: &AppWindow, title: &crate::tracking::SimklTitleRef, score: Option<u8>) {
    scored(w, |t, item_id| t.simkl_scored(app, item_id, title, score));
}

/// `take` gives the target the new score, if it is the one that was scored.
fn scored(w: &AppWindow, take: impl Fn(&mut RatingTarget, &str) -> bool) {
    let st = w.global::<AppState>();
    let Ok(mut o) = OPEN.lock() else { return };
    for page in Page::ALL {
        let Some(open) = &mut o[page as usize] else { continue };
        if !open.targets.iter_mut().any(|t| take(t, &open.item.id)) {
            continue;
        }
        let in_sheet = st.get_rate_sheet_open() && sheet_page() == page;
        if in_sheet {
            st.set_rate_targets(model(rows(&open.targets)));
        }
        // The offer is over once nothing it asks about lacks a score, but not
        // under a sheet that was opened from it and still needs it.
        if page == Page::Finished && !in_sheet && !unrated(&open.targets) {
            o[page as usize] = None;
            page.set_button(&st, false, 0);
        } else {
            page.set_button(&st, true, shown_score(&open.targets));
        }
    }
}

fn rows(targets: &[RatingTarget]) -> Vec<RateTarget> {
    targets
        .iter()
        .map(|t| RateTarget {
            service: t.service.into(),
            scope: t.scope.as_str().into(),
            current: t.current.map_or(0, i32::from),
            waiting: t.waiting,
            selected: true,
        })
        .collect()
}

/// `score`: picked on the offer card (0: none yet). There only the services
/// without a score are ticked, so an older one isn't replaced unasked.
fn open_sheet(w: &AppWindow, page: Page, score: Option<i32>) {
    let Ok(o) = OPEN.lock() else { return };
    let st = w.global::<AppState>();
    let Some(open) = &o[page as usize] else { return };
    *SHEET.lock().unwrap_or_else(|e| e.into_inner()) = page;
    let mut targets = rows(&open.targets);
    if page == Page::Finished {
        for (row, t) in targets.iter_mut().zip(&open.targets) {
            row.selected = t.unrated();
        }
    }
    st.set_rate_sheet_title(open.item.name.as_str().into());
    st.set_rate_targets(model(targets));
    st.set_rate_score(score.unwrap_or_else(|| shown_score(&open.targets)));
    st.set_rate_error(Default::default());
    st.set_rate_sheet_open(true);
}

/// Queues `score` (`None`: clear) for the ticked targets and shows it at once.
fn send(app: &AppRef, w: &AppWindow, score: Option<u8>) {
    let st = w.global::<AppState>();
    let rows = st.get_rate_targets();
    let Ok(mut o) = OPEN.lock() else { return };
    let page = sheet_page();
    let Some(open) = &mut o[page as usize] else { return };
    let picked: Vec<usize> = (0..open.targets.len())
        .filter(|&i| rows.row_data(i).is_some_and(|r| r.selected))
        .collect();
    if picked.is_empty() {
        return;
    }
    let chosen: Vec<RatingTarget> = picked.iter().map(|&i| open.targets[i].clone()).collect();
    if let Err(e) = tracking::rate(app, &open.item, &chosen, score) {
        // The sheet stays open with the score still picked, saying why.
        st.set_rate_error(e.into());
        return;
    }
    st.set_rate_error(Default::default());
    for &i in &picked {
        open.targets[i].current = score.map(|s| open.targets[i].keeps(s));
        open.targets[i].waiting = true;
    }
    page.set_button(&st, true, shown_score(&open.targets));
    st.set_rate_sheet_open(false);
    // The same title may be open on another page, under this one, or be the
    // one the offer card asks about.
    let id = open.item.id.clone();
    for other in Page::ALL.into_iter().filter(|p| *p != page) {
        if let Some(open) = o[other as usize].as_mut().filter(|o| o.item.id == id) {
            for t in &mut open.targets {
                if chosen.iter().any(|c| c.same_place(t)) {
                    t.current = score.map(|s| t.keeps(s));
                    t.waiting = true;
                }
            }
            other.set_button(&st, !open.targets.is_empty(), shown_score(&open.targets));
        }
    }
    // So do the tracker pills, which may be under the offer's sheet, and the
    // pages kept of it on AniList and Simkl.
    for t in &chosen {
        let kept = score.map(|s| t.keeps(s));
        if let Some((on, media_id)) = t.anilist_media()
            && EntryId::AniList(media_id).named_on() == on
        {
            crate::everywhere::scored(app, w, EntryId::AniList(media_id), kept);
        }
        let catalog = if t.is_simkl_film() { Catalog::Movie } else { Catalog::Tv };
        let mut simkl: Vec<u64> = t.simkl_title().into_iter().collect();
        if Page::Details.shows(&st, &id) || (page == Page::Details && is_entry(&st)) {
            let lines = st.get_tracker_lines();
            let about = |l: &crate::TrackerLine| t.is_pill(&id, &l.service, &l.id);
            // The rating may know the title only by its other ids.
            simkl.extend(lines.iter().filter(about).filter_map(|l| crate::titles::simkl_id(&l.id)).map(|e| e.1));
            crate::app::update_rows(&lines, about, |l| l.score = crate::lists::bubble(&l.service, kept.map(u32::from)).into());
        }
        for simkl in simkl {
            crate::everywhere::scored(app, w, EntryId::Simkl(catalog, simkl), kept);
        }
    }
    // A lookup under way may have read the score before this.
    crate::extras::trackers_changed(app, w);
    // The offer is over once it was answered, here or on a page.
    let finished = &mut o[Page::Finished as usize];
    if page == Page::Finished || finished.as_ref().is_some_and(|o| !unrated(&o.targets)) {
        *finished = None;
        Page::Finished.set_button(&st, false, 0);
    }
    // Say it went out: the trackers get it from the sync queue shortly.
    let to = crate::tracking::Services::of(|s| chosen.iter().any(|t| t.service == s.name())).names();
    app.toast_info_about(MessageGroup::Lists, if score.is_some() { format!("Rating saved · sending to {to}") } else { format!("Rating removed · sending to {to}") });
}

// ----- The offer after finishing something ----------------------------------------------

/// Called on the UI thread when `item` (a movie or episode) was watched to
/// the end. When that finishes a movie or a season that a connected tracker
/// has no score for, the offer card gets it; the card waits for the player
/// to close, so autoplay into the next season isn't interrupted.
pub fn offer(app: &AppRef, item: &Item) {
    if !crate::prefs::get().ask_rating || !tracking::can_rate() {
        return;
    }
    let generation = GEN[Page::Finished as usize].load(Ordering::SeqCst);
    let number = OFFERS.fetch_add(1, Ordering::SeqCst) + 1;
    let item = item.clone();
    let app2 = app.clone();
    let app3 = app.clone();
    app.spawn(async move { rating_offer::find(&app2, item).await }, move |w, found| {
        let Some(Offer { title, season_id, targets, what }) = found else { return };
        let open = Open { item: title, season_id, targets };
        // Signed out meanwhile, or a later one is already here.
        if GEN[Page::Finished as usize].load(Ordering::SeqCst) != generation
            || NEWEST_OFFER.fetch_max(number, Ordering::SeqCst) > number
        {
            return;
        }
        if w.global::<AppState>().get_rate_sheet_open() && sheet_page() == Page::Finished {
            *next_offer() = Some((open, what));
        } else {
            show_offer(&app3, w, open, what);
        }
    });
}

/// Puts away the offer showing; one still being looked up may follow.
fn dismiss_offer(w: &AppWindow) {
    if let Ok(mut o) = OPEN.lock() {
        o[Page::Finished as usize] = None;
    }
    Page::Finished.set_button(&w.global::<AppState>(), false, 0);
}

/// Once the sheet has closed: the offer that waited for it.
fn show_waiting_offer(app: &AppRef, w: &AppWindow) {
    if w.global::<AppState>().get_rate_sheet_open() {
        return;
    }
    let waiting = next_offer().take();
    if let Some((open, what)) = waiting {
        show_offer(app, w, open, what);
    }
}

fn show_offer(app: &AppRef, w: &AppWindow, mut open: Open, what: String) {
    // It may have been rated on its page while this was looked up or waited.
    for t in &mut open.targets {
        t.refresh(app, &open.item.id);
    }
    if !unrated(&open.targets) {
        return;
    }
    let st = w.global::<AppState>();
    st.set_rate_offer_title(open.item.name.as_str().into());
    st.set_rate_offer_what(what.into());
    st.set_rate_offer_has_poster(false);
    let item = open.item.clone();
    if let Ok(mut o) = OPEN.lock() {
        o[Page::Finished as usize] = Some(open);
    }
    let poster = item.image_tag(ImageType::Primary).zip(app.jf());
    if let Some((tag, jf)) = poster {
        let url = jf.image_url(&item.id, ImageType::Primary, Some(OFFER_POSTER_W), Some(tag));
        let (ui, id) = (app.ui.clone(), item.id.clone());
        app.images.load(url, move |img| {
            let still = OPEN.lock().is_ok_and(|o| o[Page::Finished as usize].as_ref().is_some_and(|o| o.item.id == id));
            if let (true, Some(w)) = (still, ui.upgrade()) {
                let st = w.global::<AppState>();
                st.set_rate_offer_poster(img);
                st.set_rate_offer_has_poster(true);
            }
        });
    }
    Page::Finished.set_button(&st, true, 0);
}
