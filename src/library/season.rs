//! The episodes of the season on a series' page: what the server lists, the
//! downloads among them, and the ones that the page's filter lets through.
//!
//! `AppState.episodes` only has what shows. The whole season is kept here, and
//! every change goes through [`fill`]. Without the server the season is what is
//! downloaded of it. A download that the server no longer has stays where its
//! number puts it, and a season that only downloads are left of is among the
//! others ([`with_here`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use kuragari_core::downloads::{Entry, Unwatched, next_of, season_name, season_of, seasons_of};

use super::*;
use crate::app::edit_model;

/// The season that an episode belongs to, whichever one lists it.
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Home {
    pub(crate) number: Option<i32>,
    pub(crate) id: Option<String>,
}

/// An episode as the server lists it.
#[derive(Clone)]
pub(super) struct Listed {
    pub(super) row: Episode,
    pub(super) number: Option<i32>,
    pub(super) home: Home,
    /// A special listed inside a regular season.
    pub(super) apart: bool,
    /// Where its still is.
    pub(super) still: Option<String>,
}

/// Where the still of an episode comes from: the one kept with its download
/// shows until the server's is here.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Still {
    pub(super) url: Option<String>,
    pub(super) saved: Option<PathBuf>,
}

#[derive(Default)]
struct List {
    /// The season's id in `AppState.seasons`. While another one loads it still
    /// is the one before.
    season: SharedString,
    /// `None`: only what is downloaded is known.
    server: Option<Vec<Listed>>,
    /// All of it in order, whatever the filter hides. Those near the view have
    /// their stills (`stills.rs`).
    all: Vec<Episode>,
    /// Episode id -> its still.
    stills: HashMap<String, Still>,
}

thread_local! {
    static LIST: RefCell<List> = RefCell::default();
    /// The page's order and filter, off again once it is left.
    static FILTER: RefCell<Menu> = RefCell::default();
}

/// Counts the lists that wait for the one before to fade out.
static TURN: AtomicU64 = AtomicU64::new(0);

/// The id of a season that only downloads are left of, or known of.
const HERE: &str = "here:";

pub(crate) fn is_here(season: &str) -> bool {
    season.starts_with(HERE)
}

/// The one that downloads count as `number`. They have 0 for one without a
/// number (-1) too.
fn numbered(seasons: &[Season], number: i32) -> Option<&Season> {
    seasons.iter().find(|s| s.number == number).or_else(|| seasons.iter().find(|s| number == 0 && s.number < 0))
}

/// The downloads in `list`, of one show, that are of the season `id`.
fn of_season<'a>(list: &'a [Entry], seasons: &'a [Season], id: &'a str) -> impl Iterator<Item = &'a Entry> {
    list.iter().filter(move |e| numbered(seasons, season_of(&e.item)).is_some_and(|s| s.id == id))
}

/// The server's seasons, with those that only downloads are left of.
fn with_here(mut seasons: Vec<Season>, list: &[Entry]) -> Vec<Season> {
    seasons.retain(|s| !is_here(&s.id));
    for number in seasons_of(list) {
        if numbered(&seasons, number).is_some() {
            continue;
        }
        let left = list.iter().filter(|e| season_of(&e.item) == number && !e.played).count() as i32;
        let at = seasons.iter().position(|s| number != 0 && s.number > number).unwrap_or(seasons.len());
        let season = Season { id: format!("{HERE}{number}").into(), name: season_name(number).into(), number, played: left == 0, unplayed: left };
        seasons.insert(at, season);
    }
    seasons
}

/// The downloads by each id that one has. Of two with the same one, the first,
/// and one whose own it is before one that only has it as a version.
fn by_id<'a>(list: impl Iterator<Item = &'a Entry> + Clone) -> HashMap<&'a str, &'a Entry> {
    let mut found = HashMap::new();
    for e in list.clone() {
        found.entry(e.id.as_str()).or_insert(e);
    }
    for (id, e) in list.flat_map(|e| e.versions().map(move |id| (id, e))) {
        found.entry(id).or_insert(e);
    }
    found
}

/// All of a season in order: what the server lists, and the downloads `here` that
/// it doesn't have. `show`: all downloads of the show.
fn merged(server: Option<&[Listed]>, here: &[&Entry], show: &[Entry]) -> Vec<Episode> {
    let Some(server) = server else {
        let unwatched = Unwatched::of(show);
        return here.iter().map(|e| crate::downloads::episode_row(e, unwatched.is_before(e) && e.item.series_id.is_some())).collect();
    };
    let downloads = by_id(show.iter());
    let mut all: Vec<(Option<i32>, Episode)> = server
        .iter()
        .map(|l| {
            let mut row = l.row.clone();
            // In another season of the downloads too: the server may have moved it.
            crate::downloads::put_download(&mut row, downloads.get(l.row.id.as_str()).copied());
            (l.number.filter(|_| !l.apart), row)
        })
        .collect();
    let listed: HashSet<&str> = server.iter().map(|l| l.row.id.as_str()).collect();
    for e in here.iter().filter(|e| !e.versions().any(|id| listed.contains(id))) {
        let number = e.item.index_number;
        let at = number.and_then(|n| all.iter().position(|(other, _)| other.is_some_and(|o| o > n))).unwrap_or(all.len());
        // Nothing can be marked up to one that the server doesn't have.
        all.insert(at, (number, crate::downloads::episode_row(e, false)));
    }
    all.into_iter().map(|(_, row)| row).collect()
}

/// Where the stills of `all` come from.
fn still_sources(all: &[Episode], server: Option<&[Listed]>, here: &[&Entry]) -> HashMap<String, Still> {
    let saved = by_id(here.iter().copied());
    let mut stills: HashMap<String, Still> = all
        .iter()
        .filter_map(|row| Some((row.id.to_string(), Still { url: None, saved: Some(saved.get(row.id.as_str())?.still()?.into()) })))
        .collect();
    for l in server.unwrap_or_default().iter().filter(|l| l.still.is_some()) {
        stills.entry(l.row.id.to_string()).or_default().url = l.still.clone();
    }
    stills
}

/// What the filter lets through, in its order.
fn filtered(all: &[Episode], filter: &Menu) -> Vec<Episode> {
    let seen = |e: &Episode| match filter.one("watched") {
        "unwatched" => !e.played,
        "watched" => e.played,
        "progress" => e.progress > 0.0,
        _ => true,
    };
    let downloaded = filter.has("only", "downloaded");
    let no_filler = filter.has("hide", "filler");
    let shows = |e: &&Episode| seen(e) && (!downloaded || !e.download_state.is_empty()) && !(no_filler && filler::is_filler(e));
    let mut rows: Vec<Episode> = all.iter().filter(shows).cloned().collect();
    if filter.one("order") == "last" {
        rows.reverse();
    }
    rows
}

/// The one to go on with: one that was begun, else the first that is left
/// after the last watched one, else the first that is left.
fn next_in(all: &[Episode]) -> Option<&Episode> {
    let after = all.iter().rposition(|e| e.played).map_or(0, |i| i + 1);
    let left = |e: &&Episode| !e.played;
    all.iter().find(|e| !e.played && e.progress > 0.0).or_else(|| all[after..].iter().find(left)).or_else(|| all.iter().find(left))
}

/// [`with_here`] for the downloads of the show `id`.
pub(super) fn with_downloaded(seasons: Vec<Season>, id: &str) -> Vec<Season> {
    with_here(seasons, &crate::downloads::marked_show(id))
}

/// Brings the page's seasons up to date with `list`, the show's downloads.
/// They stay as they are while the page knows none of the server's.
pub(crate) fn fill_seasons(w: &AppWindow, list: &[Entry]) {
    let st = w.global::<AppState>();
    let old: Vec<Season> = st.get_seasons().iter().collect();
    // The page still loads: they come with it.
    if old.is_empty() && !st.get_details_saved() {
        return;
    }
    let first = old.is_empty();
    let new = with_here(old, list);
    show_seasons(w, new, |new| if first { next_of(list).and_then(|e| index_numbered(new, season_of(&e.item))) } else { None });
}

pub(super) fn index_numbered(seasons: &[Season], number: i32) -> Option<usize> {
    let id = &numbered(seasons, number)?.id;
    seasons.iter().position(|s| s.id == *id)
}

/// Shows these seasons. The picked one stays, also when it now has the
/// server's id in place of the downloads', unless `pick` names another.
pub(super) fn show_seasons(w: &AppWindow, new: Vec<Season>, pick: impl FnOnce(&[Season]) -> Option<usize>) {
    let st = w.global::<AppState>();
    let picked = st.get_seasons().row_data(st.get_selected_season().max(0) as usize);
    let stays = || {
        let picked = picked.as_ref()?;
        new.iter().position(|s| s.id == picked.id).or_else(|| index_numbered(&new, picked.number))
    };
    let at = pick(&new).or_else(stays).unwrap_or(0) as i32;
    // One that is there under both ids is the same button.
    if let Some(new) = edit_model(&st.get_seasons(), new, |s| s.name.clone()) {
        st.set_seasons(new);
    }
    if st.get_selected_season() != at {
        st.set_selected_season(at);
    }
}

/// Turns a page that is made of its downloads to another season, at once.
pub(super) fn set_picked(w: &AppWindow, index: usize) {
    let st = w.global::<AppState>();
    st.set_selected_season(index as i32);
    if let Some(season) = st.get_seasons().row_data(index).filter(|s| !is_of(s)) {
        set_season(w, &season, None);
    }
}

/// The number that the picked season has on the page.
pub(crate) fn picked_number(w: &AppWindow) -> Option<i32> {
    let st = w.global::<AppState>();
    st.get_seasons().row_data(st.get_selected_season().max(0) as usize).map(|s| s.number.max(0))
}

/// Brings the episodes on show up to date with `show`, the show's downloads. Those
/// that stay keep their cards.
pub(crate) fn fill(w: &AppWindow, show: &[Entry]) {
    fill_as(w, show, false);
}

/// The same after something else than the downloads changed.
pub(super) fn refill(w: &AppWindow, fresh: bool) {
    let show = crate::downloads::marked_show(&w.global::<AppState>().get_details().id);
    fill_as(w, &show, fresh);
}

/// `fresh`: the cards all arrive anew.
fn fill_as(w: &AppWindow, show: &[Entry], fresh: bool) {
    let st = w.global::<AppState>();
    if st.get_details().kind != "series" {
        return;
    }
    let seasons: Vec<Season> = st.get_seasons().iter().collect();
    let mut gone = false;
    let mut filter_grew = false;
    let Some((mut rows, next, has_target, only_here, hides)) = LIST.with_borrow_mut(|list| {
        // The first one of a page that is made of its downloads.
        if list.season.is_empty() && st.get_details_saved() {
            list.season = seasons.get(st.get_selected_season().max(0) as usize)?.id.clone();
        }
        // Its season got the server's id, or the downloads' again.
        if !list.season.is_empty() && !seasons.iter().any(|s| s.id == list.season) {
            let number = list.season.strip_prefix(HERE).and_then(|n| n.parse().ok());
            list.season = number.and_then(|n| numbered(&seasons, n)).map(|s| s.id.clone()).unwrap_or_default();
            gone = list.season.is_empty() && !seasons.is_empty();
        }
        if list.season.is_empty() {
            return None;
        }
        let here: Vec<&Entry> = of_season(show, &seasons, &list.season).collect();
        let mut all = merged(list.server.as_deref(), &here, show);
        filler::put(&st.get_details().id, &mut all);
        list.stills = still_sources(&all, list.server.as_deref(), &here);
        // Stills that have arrived stay, so they aren't loaded again.
        let old: HashMap<&str, &Episode> = list.all.iter().filter(|o| o.has_thumb).map(|o| (o.id.as_str(), o)).collect();
        for row in all.iter_mut() {
            if let Some(old) = old.get(row.id.as_str()) {
                (row.thumb, row.thumb_blurred, row.has_thumb) = (old.thumb.clone(), old.thumb_blurred.clone(), true);
            }
        }
        let has_filler = all.iter().any(filler::is_filler);
        filter_grew = FILTER.with_borrow_mut(|f| crate::filters::offer_hiding_filler(f, has_filler));
        let rows = FILTER.with_borrow(|f| filtered(&all, f));
        let next = next_in(&all).map(|e| e.id.clone());
        let hides = rows.is_empty() && !all.is_empty();
        let has_target = {
            let target = st.get_episode_target();
            all.iter().any(|e| !target.is_empty() && e.id == target)
        };
        list.all = all;
        Some((rows, next, has_target, list.server.is_none(), hides))
    }) else {
        if gone {
            // Its last download was deleted: the season beside it takes its place.
            let ui = w.as_weak();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(w) = ui.upgrade() {
                    let st = w.global::<AppState>();
                    st.invoke_select_season(st.get_selected_season());
                }
            });
        }
        return;
    };
    if filter_grew {
        show_filter(w);
    }
    crate::downloads::mark_picked_episodes(&mut rows);
    let target = st.get_episode_target();
    let mark = rows.iter().position(|r| !target.is_empty() && r.id == target);
    let to = mark.or_else(|| rows.iter().position(|r| next.as_ref() == Some(&r.id)));
    let now = st.get_episodes();
    if !now.iter().map(|e| e.id).eq(rows.iter().map(|e| e.id.clone())) {
        // The cards that stay glide to their places, and new ones fade in.
        st.set_episodes_edited(true);
        let ui = w.as_weak();
        slint::Timer::single_shot(EDITED, move || {
            if let Some(w) = ui.upgrade() {
                w.global::<AppState>().set_episodes_edited(false);
            }
        });
    }
    let new = if fresh { Some(model(rows)) } else { edit_model(&now, rows, |e| e.id.clone()) };
    if let Some(new) = new {
        st.set_episodes_edited(false);
        st.set_episodes(new);
        st.set_episodes_turn(st.get_episodes_turn().wrapping_add(1));
    }
    stills::follow(w);
    st.set_episode_mark(mark.map_or(-1, |i| i as i32));
    st.set_episode_next(to.map_or(-1, |i| i as i32));
    st.set_episode_next_hidden(to.is_none() && (next.is_some() || has_target));
    st.set_episodes_local(only_here);
    st.set_episodes_hidden(hides);
    if st.get_downloads_selecting() {
        crate::downloads::selection_changed(w);
    }
}

/// Long enough for the new cards to be made.
const EDITED: Duration = Duration::from_millis(60);

/// The whole season on the page, whatever its filter hides.
pub(crate) fn all_episodes() -> Vec<Episode> {
    LIST.with_borrow(|l| l.all.clone())
}

pub(crate) fn episode_shown(id: &str) -> Option<Episode> {
    LIST.with_borrow(|l| l.all.iter().find(|e| e.id == id).cloned())
}

/// Where the server has the episode `id` of those on the page, and its number
/// there, which the row of a special inside a regular season doesn't show.
pub(crate) fn place_of(id: &str) -> (Home, Option<i32>) {
    LIST.with_borrow(|l| l.server.iter().flatten().find(|e| e.row.id == id).map(|e| (e.home.clone(), e.number))).unwrap_or_default()
}

/// The server lists the episode `id`, as far as is known.
pub(crate) fn is_listed(id: &str) -> bool {
    LIST.with_borrow(|l| l.server.as_ref().is_none_or(|s| s.iter().any(|e| e.row.id == id)))
}

/// Changes the episodes that `which` picks, as the server has them.
pub(crate) fn update_episodes(w: &AppWindow, which: impl Fn(&Episode) -> bool, change: impl Fn(&mut Episode)) {
    let any = LIST.with_borrow_mut(|l| {
        let mut any = false;
        for e in l.server.iter_mut().flatten().filter(|e| which(&e.row)) {
            change(&mut e.row);
            any = true;
        }
        any
    });
    if any {
        refill(w, false);
    }
}

/// Where the still of the episode `id` comes from.
pub(super) fn still_of(id: &str) -> Still {
    LIST.with_borrow(|l| l.stills.get(id).cloned()).unwrap_or_default()
}

/// Gives the episode `id` its still and the blurred copy of it, or takes them away
/// (`None`): only its card changes.
pub(super) fn set_still(w: &AppWindow, id: &str, still: Option<(slint::Image, slint::Image)>) {
    let has = still.is_some();
    let (still, blurred) = still.unwrap_or_default();
    let put = |r: &mut Episode| (r.thumb, r.thumb_blurred, r.has_thumb) = (still.clone(), blurred.clone(), has);
    LIST.with_borrow_mut(|l| l.all.iter_mut().filter(|r| r.id == id).for_each(put));
    update_rows(&w.global::<AppState>().get_episodes(), |r| r.id == id, put);
}

/// "Hide spoilers" was turned on: the stills that are here already need their
/// blurred copies, which `stills.rs` leaves out without it.
pub(crate) fn blur_stills(app: &AppRef, w: &AppWindow) {
    let bare: Vec<(String, slint::Image)> =
        LIST.with_borrow(|l| l.all.iter().filter(|e| e.has_thumb && e.thumb_blurred.size().width == 0).map(|e| (e.id.to_string(), e.thumb.clone())).collect());
    for (id, still) in bare {
        let from = still_of(&id);
        let Some(from) = from.url.or_else(|| Some(from.saved?.to_string_lossy().into_owned())) else {
            // A download without a saved still, and the server is away.
            let copy = crate::images::blurred(&still);
            set_still(w, &id, Some((still, copy)));
            continue;
        };
        let ui = w.as_weak();
        let same = still.clone();
        crate::images::blurred_later(&app.rt, &from, &same, move |blurred| {
            if let Some(w) = ui.upgrade()
                && episode_shown(&id).is_some_and(|e| e.has_thumb && e.thumb == still)
            {
                set_still(&w, &id, Some((still, blurred)));
            }
        });
    }
}

/// The page shows episodes of the season `id` already, also when that had
/// another id before.
pub(super) fn is_of(season: &Season) -> bool {
    LIST.with_borrow(|l| !l.season.is_empty() && (l.season == season.id || l.season.strip_prefix(HERE) == Some(season.number.max(0).to_string().as_str())))
}

/// The server's list of a season is here, or (`None`) only what is downloaded
/// of it is known.
pub(super) fn set_season(w: &AppWindow, season: &Season, server: Option<Vec<Listed>>) {
    next_gen(&TURN);
    w.global::<AppState>().set_episodes_emptying(false);
    if server.is_some() {
        stills::try_again();
    }
    LIST.with_borrow_mut(|l| {
        if l.season != season.id {
            l.season = season.id.clone();
        }
        l.server = server;
    });
    refill(w, false);
}

/// Something of the season is downloaded.
pub(super) fn has_here(w: &AppWindow, season: &Season) -> bool {
    let st = w.global::<AppState>();
    let show = crate::downloads::show_entries(&st.get_details().id);
    let seasons: Vec<Season> = st.get_seasons().iter().collect();
    of_season(&show, &seasons, &season.id).next().is_some()
}

/// Lists only what is downloaded of `season`, once the one before has faded out.
pub(super) fn list_here(w: &AppWindow, season: Season) {
    if is_of(&season) {
        return set_season(w, &season, None);
    }
    turn(w, move |w| set_season(w, &season, None));
}

/// Runs `then` once the episodes on show have faded out.
fn turn(w: &AppWindow, then: impl FnOnce(&AppWindow) + 'static) {
    let turn = next_gen(&TURN);
    let st = w.global::<AppState>();
    if st.get_episodes().row_count() == 0 {
        return then(w);
    }
    st.set_episodes_emptying(true);
    let ui = w.as_weak();
    slint::Timer::single_shot(LEAVE, move || {
        if let Some(w) = ui.upgrade().filter(|_| is_current(&TURN, turn)) {
            w.global::<AppState>().set_episodes_emptying(false);
            then(&w);
        }
    });
}

/// `Theme.leave`, and a frame.
pub(super) const LEAVE: Duration = Duration::from_millis(150);

/// Nothing is listed: another page, or the season didn't load.
pub(super) fn clear(w: &AppWindow) {
    next_gen(&TURN);
    LIST.take();
    stills::forget();
    let st = w.global::<AppState>();
    st.set_episodes(model(Vec::new()));
    st.set_episodes_emptying(false);
    st.set_episodes_local(false);
    st.set_episodes_hidden(false);
    st.set_episode_mark(-1);
    st.set_episode_next(-1);
    st.set_episode_next_hidden(false);
    if st.get_downloads_selecting() {
        crate::downloads::selection_changed(w);
    }
}

/// A pick in the page's Filter menu.
pub(super) fn filter_changed(w: &AppWindow, change: impl FnOnce(&mut Menu) -> bool) {
    if FILTER.with_borrow_mut(change) {
        show_filter(w);
        turn(w, |w| {
            refill(w, true);
        });
    }
}

/// The page is left, or opened anew: everything shows, in order.
pub(super) fn reset_filter(w: &AppWindow) {
    let menu = crate::filters::episodes_menu();
    if FILTER.with_borrow(|f| *f != menu) {
        let was = FILTER.replace(menu);
        show_filter(w);
        // The page keeps its episodes when it is opened again.
        if !was.groups.is_empty() {
            refill(w, false);
        }
    }
}

fn show_filter(w: &AppWindow) {
    let st = w.global::<AppState>();
    FILTER.with_borrow(|m| {
        if let Some(ui) = m.update_ui(&st.get_episode_filters()) {
            st.set_episode_filters(ui);
        }
        st.set_episode_filter_active(m.active() as i32);
    });
}

/// The page is made of what is downloaded of the show, as far as the server
/// hasn't said more.
pub(crate) fn only_here(w: &AppWindow) {
    clear(w);
    let st = w.global::<AppState>();
    st.set_episodes_loading(false);
    st.set_episodes_error(SharedString::new());
    st.set_seasons(model(Vec::new()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::{Item, ItemKind};

    /// The download of episode `n` of the season `s`.
    fn download(id: &str, s: i32, n: Option<i32>) -> Entry {
        Entry {
            id: id.into(),
            item: Item {
                id: id.into(),
                name: format!("Episode {id}"),
                kind: ItemKind::Episode,
                series_id: Some("show".into()),
                parent_index_number: Some(s),
                index_number: n,
                ..Item::default()
            },
            state: kuragari_core::downloads::State::Done,
            ..Entry::default()
        }
    }

    fn season(id: &str, number: i32) -> Season {
        Season { id: id.into(), name: format!("Season {number}").into(), number, ..Default::default() }
    }

    fn listed(id: &str, number: i32) -> Listed {
        Listed { row: Episode { id: id.into(), ..Default::default() }, number: Some(number), home: Home::default(), apart: false, still: None }
    }

    fn row(id: &str, played: bool, progress: f32, here: bool) -> Episode {
        Episode { id: id.into(), played, progress, download_state: if here { "done" } else { "" }.into(), ..Default::default() }
    }

    #[test]
    fn hides_filler_and_keeps_recaps() {
        let one = |id: &str, filler: &str| Episode { filler: filler.into(), ..row(id, false, 0.0, false) };
        let all = [one("1", ""), one("2", "Filler"), one("3", "Recap")];
        let mut m = crate::filters::episodes_menu();
        assert!(!m.pick("hide", "filler"), "only offered where there is some");
        assert!(crate::filters::offer_hiding_filler(&mut m, true));
        assert!(!crate::filters::offer_hiding_filler(&mut m, true));
        assert_eq!(ids(&filtered(&all, &m)), ["1", "2", "3"]);
        assert!(m.pick("hide", "filler"));
        assert_eq!((ids(&filtered(&all, &m)), m.active()), (vec!["1", "3"], 1));
        // Another season without any keeps the pick, so it can be taken back.
        assert!(!crate::filters::offer_hiding_filler(&mut m, false));
        m.reset();
        assert!(crate::filters::offer_hiding_filler(&mut m, false));
        assert_eq!(m, crate::filters::episodes_menu());
    }

    fn ids(rows: &[Episode]) -> Vec<&str> {
        rows.iter().map(|r| r.id.as_str()).collect()
    }

    fn season_ids(seasons: &[Season]) -> Vec<&str> {
        seasons.iter().map(|s| s.id.as_str()).collect()
    }

    #[test]
    fn a_season_the_server_lost_stands_in_its_place() {
        let server = vec![season("a", 1), season("c", 3), season("sp", 0)];
        let list = [download("x", 2, Some(1)), download("y", 1, Some(1)), download("z", 0, Some(1))];
        let all = with_here(server, &list);
        assert_eq!(season_ids(&all), ["a", "here:2", "c", "sp"]);
        assert!(!all[1].played && all[1].unplayed == 1);
        // Once its download is gone, so is the season.
        assert_eq!(season_ids(&with_here(all, &list[1..])), ["a", "c", "sp"]);
    }

    #[test]
    fn without_the_server_the_seasons_are_the_downloaded_ones() {
        let list = [download("z", 0, Some(1)), download("x", 2, Some(1)), download("y", 1, Some(1))];
        assert_eq!(season_ids(&with_here(Vec::new(), &list)), ["here:1", "here:2", "here:0"]);
    }

    #[test]
    fn a_season_without_a_number_is_the_downloads_specials() {
        let all = with_here(vec![season("a", 1), season("odd", -1)], &[download("x", 0, None)]);
        assert_eq!(season_ids(&all), ["a", "odd"]);
        assert_eq!(index_numbered(&all, 0), Some(1));
        assert_eq!(index_numbered(&all, 4), None);
    }

    #[test]
    fn downloads_stand_among_the_servers_episodes() {
        let server = [listed("e1", 1), listed("e2", 2), listed("e4", 4)];
        // One the server has, one that it lost, and one without a number.
        let show = [download("e2", 1, Some(2)), download("old3", 1, Some(3)), download("bonus", 1, None)];
        let here: Vec<&Entry> = show.iter().collect();
        let all = merged(Some(&server), &here, &show);
        assert_eq!(ids(&all), ["e1", "e2", "old3", "e4", "bonus"]);
        assert_eq!(all.iter().map(|e| e.download_state.as_str()).collect::<Vec<_>>(), ["", "done", "done", "", "done"]);
        assert!(all.iter().all(|e| !e.behind));
        assert_eq!(ids(&merged(None, &here, &show)), ["e2", "old3", "bonus"]);
    }

    #[test]
    fn stills_come_from_the_server_and_the_downloads() {
        let server = [Listed { still: Some("1".into()), ..listed("e1", 1) }, Listed { still: Some("2".into()), ..listed("e2", 2) }, listed("e3", 3)];
        let saved = |id: &str, n, old: &[&str]| Entry { thumb: Some(format!("{id}.jpg")), old_ids: old.iter().map(|o| o.to_string()).collect(), ..download(id, 1, Some(n)) };
        // One that the server knows under a newer id, and one that it lost.
        let show = [saved("before", 2, &["e2"]), saved("gone", 4, &[])];
        let here: Vec<&Entry> = show.iter().collect();
        let stills = still_sources(&merged(Some(&server), &here, &show), Some(&server), &here);
        let of = |id: &str| stills.get(id).map(|s| (s.url.as_deref(), s.saved.as_deref().and_then(|p| p.to_str())));
        assert_eq!(of("e1"), Some((Some("1"), None)));
        assert_eq!(of("e2"), Some((Some("2"), Some("before.jpg"))));
        assert_eq!(of("e3"), None);
        assert_eq!(of("gone"), Some((None, Some("gone.jpg"))));
    }

    #[test]
    fn a_special_among_the_episodes_doesnt_move_a_download() {
        let mut special = listed("sp9", 9);
        special.apart = true;
        let server = [listed("e1", 1), special, listed("e3", 3)];
        let show = [download("old2", 1, Some(2))];
        assert_eq!(ids(&merged(Some(&server), &[&show[0]], &show)), ["e1", "sp9", "old2", "e3"]);
    }

    #[test]
    fn a_special_among_the_episodes_keeps_its_own_season() {
        let home = |number, id: &str| Home { number: Some(number), id: Some(id.into()) };
        let server = vec![Listed { home: home(1, "s1"), ..listed("e1", 1) }, Listed { home: home(0, "s0"), apart: true, ..listed("sp9", 9) }];
        // Another season may be picked already while this one still shows.
        LIST.set(List { season: "s1".into(), server: Some(server), ..List::default() });
        assert_eq!(place_of("e1"), (home(1, "s1"), Some(1)));
        assert_eq!(place_of("sp9"), (home(0, "s0"), Some(9)));
        assert_eq!(place_of("gone"), (Home::default(), None));
        LIST.set(List::default());
    }

    #[test]
    fn a_mark_the_server_hasnt_heard_of_counts_more_than_its_own() {
        let mut e = download("e1", 1, Some(1));
        e.played = true;
        let row = |e: &Entry| merged(Some(&[listed("e1", 1)]), &[e], std::slice::from_ref(e))[0].played;
        assert!(!row(&e));
        e.pending_sync = true;
        assert!(row(&e));
    }

    #[test]
    fn the_filter_picks_and_orders() {
        let all = [row("1", true, 0.0, true), row("2", false, 0.4, true), row("3", false, 0.0, false)];
        let with = |picks: &[(&str, &str)]| {
            let mut m = crate::filters::episodes_menu();
            for (group, choice) in picks {
                assert!(m.pick(group, choice), "{group} {choice}");
            }
            (filtered(&all, &m).iter().map(|e| e.id.to_string()).collect::<Vec<_>>(), m.active())
        };
        assert_eq!(with(&[]), (vec!["1".into(), "2".into(), "3".into()], 0));
        assert_eq!(with(&[("watched", "unwatched")]), (vec!["2".into(), "3".into()], 1));
        assert_eq!(with(&[("watched", "watched")]), (vec!["1".into()], 1));
        assert_eq!(with(&[("watched", "progress")]), (vec!["2".into()], 1));
        // The order hides nothing, so it doesn't count.
        assert_eq!(with(&[("only", "downloaded"), ("order", "last")]), (vec!["2".into(), "1".into()], 1));
    }

    #[test]
    fn the_next_one_is_begun_or_after_the_last_watched() {
        let next = |all: &[Episode]| next_in(all).map(|e| e.id.to_string());
        let left = |id| row(id, false, 0.0, false);
        let seen = |id| row(id, true, 0.0, false);
        assert_eq!(next(&[left("1"), seen("2"), left("3")]).as_deref(), Some("3"));
        assert_eq!(next(&[left("1"), row("2", false, 0.2, false), seen("3"), left("4")]).as_deref(), Some("2"));
        assert_eq!(next(&[left("1"), seen("2")]).as_deref(), Some("1"));
        assert_eq!(next(&[seen("1")]), None);
        assert_eq!(next(&[]), None);
    }
}
