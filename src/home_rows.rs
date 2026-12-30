//! Which rows Home shows, and in what order (Settings > Home >
//! Rows on Home).
//!
//! Home's rows load into two models: `AppState.home-rows` (Jellyfin's rows
//! and Airing this week) and `AppState.discover-rows` (Seerr's). The page
//! itself draws `AppState.home-view`: both of them, without the rows turned
//! off, in the user's order. [`arrange`] rebuilds it and has to run after
//! anything that adds, removes or replaces a row (changing a row's cards in
//! place needs nothing, the models share them).
//!
//! Rows are told apart by `HomeRow.key`, not their title: a renamed library
//! keeps its place.

pub use kuragari_core::arrange::Arrangement;
pub use kuragari_core::discover::SEERR;
pub use kuragari_core::home::{AIRING, CONTINUE, FAVOURITES, NEXT_UP, is_seerr, latest_key, shows_any_seerr};
use kuragari_core::home::{move_row, usual_order};
#[cfg(test)]
pub use kuragari_core::discover::{POPULAR, TRENDING};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::{AppState, AppWindow, HomeRow, Prefs, ReorderRow, row_choices};

/// Rebuilds `home-view` from the loaded rows. `libraries`: (id, name) of the
/// known ones. Rows that stay in the same
/// order are left alone; a new one is put in place (it plays Home's row
/// entrance if `home-enter` is set).
pub fn arrange(w: &AppWindow, a: &Arrangement, libraries: &[(String, String)]) {
    let st = w.global::<AppState>();
    let home: Vec<HomeRow> = st.get_home_rows().iter().collect();
    // Seerr's rows stay away while Home shows its empty or error state. With
    // rows turned off, "nothing loaded" doesn't mean the server is empty.
    let seerr_on = !home.is_empty() || st.get_has_hero() || (!a.hidden.is_empty() && st.get_home_error().is_empty());
    let mut rows = home;
    if seerr_on {
        rows.extend(st.get_discover_rows().iter());
    }
    let view = view_rows(rows, a, &keys(&listed(w, libraries)), st.get_home_offline());
    st.set_home_some_hidden(!a.hidden.is_empty());
    apply(w, view);
    st.set_home_skeleton(ModelRc::new(VecModel::from(skeleton(a))));
}

/// The rows Home draws, in order, with how each is drawn.
fn view_rows(rows: Vec<HomeRow>, a: &Arrangement, listed: &[String], offline: bool) -> Vec<HomeRow> {
    let loaded: Vec<String> = rows.iter().map(|r| r.key.to_string()).collect();
    let mut order = a.sorted(&usual_order(listed, &loaded));
    order.retain(|k| a.shows(k));
    if offline {
        // What's downloaded first: Seerr can't take a request now.
        order.sort_by_key(|k| is_seerr(k));
    }
    let mut out: Vec<HomeRow> = order.iter().filter_map(|k| rows.iter().find(|r| r.key == k.as_str()).cloned()).collect();
    for r in &mut out {
        r.seerr = is_seerr(&r.key);
    }
    // The first row of stills gets three big cards; later ones four.
    if let Some(first) = out.iter_mut().find(|r| r.wide) {
        first.big = true;
    }
    // One quiet line says where Seerr's rows come from. When they close the
    // page a hairline sets them apart as well; between library rows it
    // would cut the page in two.
    if let Some(i) = out.iter().position(|r| r.seerr) {
        let closing = i > 0 && out[i..].iter().all(|r| r.seerr);
        out[i].lead = if closing { 2 } else { 1 };
    }
    out
}

/// How long a row takes to close (`Theme.move`, and a frame).
const CLOSES: std::time::Duration = std::time::Duration::from_millis(260);

fn apply(w: &AppWindow, new: Vec<HomeRow>) {
    let st = w.global::<AppState>();
    let view = st.get_home_view();
    if !view.iter().filter(|r| !r.leaving).map(|r| r.key).eq(new.iter().map(|r| r.key.clone())) {
        st.set_home_view_changes(st.get_home_view_changes() + 1);
    }
    let Some(vec) = view.as_any().downcast_ref::<VecModel<HomeRow>>() else {
        st.set_home_view(ModelRc::new(VecModel::from(new)));
        return;
    };
    if update(vec, new) {
        let ui = w.as_weak();
        slint::Timer::single_shot(CLOSES, move || {
            let Some(w) = ui.upgrade() else { return };
            let st = w.global::<AppState>();
            if let Some(vec) = st.get_home_view().as_any().downcast_ref::<VecModel<HomeRow>>() {
                for i in (0..vec.row_count()).rev() {
                    if vec.row_data(i).is_some_and(|r| r.leaving) {
                        vec.remove(i);
                        // The rows below have other numbers now, and the
                        // keyboard's ring goes by them.
                        st.set_home_view_changes(st.get_home_view_changes() + 1);
                    }
                }
            }
        });
    }
}

/// Changes the rows in place, so those that stay aren't built again. Returns
/// whether some are closing: they stay in `vec`, marked, until taken out.
fn update(vec: &VecModel<HomeRow>, new: Vec<HomeRow>) -> bool {
    let stays = |r: &HomeRow| new.iter().any(|n| n.key == r.key);
    let staying: Vec<_> = vec.iter().filter(|r| stays(r)).map(|r| r.key).collect();
    // Another page's worth of rows, or another order: all at once.
    if staying.is_empty() || !new.iter().map(|r| &r.key).filter(|k| staying.contains(k)).eq(staying.iter()) {
        vec.set_vec(new);
        return false;
    }
    let mut closing = false;
    for i in 0..vec.row_count() {
        if let Some(r) = vec.row_data(i).filter(|r| !stays(r)) {
            closing = true;
            if !r.leaving {
                vec.set_row_data(i, HomeRow { leaving: true, ..r });
            }
        }
    }
    let mut i = 0;
    for row in new {
        while vec.row_data(i).is_some_and(|r| r.leaving && r.key != row.key) && vec.iter().skip(i).any(|r| r.key == row.key) {
            i += 1;
        }
        match vec.row_data(i) {
            Some(r) if r == row => {}
            Some(r) if r.key == row.key => vec.set_row_data(i, row),
            _ => vec.insert(i, row),
        }
        i += 1;
    }
    closing
}

/// The first two rows Home is expected to open with, for its placeholders:
/// how many stills across, or 0 for a row of posters.
fn skeleton(a: &Arrangement) -> Vec<i32> {
    // Airing this week arrives after the page and Favourites may be empty, so
    // they have no placeholder;
    // one library stands for them all until their names are known.
    let library = latest_key("");
    let known = a.order.iter().any(|k| k.starts_with("latest:"));
    let mut usual = vec![CONTINUE.to_string(), NEXT_UP.to_string()];
    if !known {
        usual.push(library);
    }
    let mut wide = 0;
    let rows: Vec<i32> = a
        .full_order(&usual)
        .iter()
        .filter(|k| a.shows(k) && *k != AIRING && *k != FAVOURITES && !is_seerr(k))
        .take(2)
        .map(|k| {
            if k == CONTINUE || k == NEXT_UP {
                wide += 1;
                if wide == 1 { 3 } else { 4 }
            } else {
                0
            }
        })
        .collect();
    // Only rows without a placeholder of their own are on.
    if rows.is_empty() && (a.shows(AIRING) || a.shows(FAVOURITES) || shows_any_seerr(a)) { vec![0] } else { rows }
}

// ----- Settings' list -------------------------------------------------------

/// A row Settings can list: its key and title.
type Listed = (String, String);

/// Every row that can show now, in the usual order. `libraries`: (id, name).
pub fn listed(w: &AppWindow, libraries: &[(String, String)]) -> Vec<Listed> {
    let st = w.global::<AppState>();
    let mut out: Vec<Listed> = vec![(CONTINUE.into(), "Continue Watching".into()), (NEXT_UP.into(), "Next Up".into())];
    if st.get_anilist().connected || st.get_simkl().connected {
        out.push((AIRING.into(), "Airing this week".into()));
    }
    out.push((FAVOURITES.into(), "Favourites".into()));
    out.extend(libraries.iter().map(|(id, name)| (latest_key(id), format!("Recently Added in {name}"))));
    if st.get_seerr_enabled() {
        out.extend(SEERR.iter().map(|(k, t)| (k.to_string(), t.to_string())));
    }
    out
}

fn keys(listed: &[Listed]) -> Vec<String> {
    listed.iter().map(|(k, _)| k.clone()).collect()
}

/// Fills Settings' list; `rebuild` as in [`row_choices::update`].
pub fn show_choices(w: &AppWindow, a: &Arrangement, listed: &[Listed], rebuild: bool) {
    let ui = w.global::<Prefs>();
    let order = a.sorted(&keys(listed));
    let st = w.global::<AppState>();
    // The airing times are AniList's, also for MyAnimeList's list.
    let airs_from = match (st.get_anime_list(), st.get_simkl().connected) {
        (true, true) => "AniList and Simkl",
        (false, true) => "Simkl",
        _ => "AniList",
    };
    let rows = order.iter().enumerate().filter_map(|(pos, key)| {
        let (_, title) = listed.iter().find(|(k, _)| k == key)?;
        let source = if is_seerr(key) {
            "Seerr"
        } else if key == AIRING {
            airs_from
        } else {
            ""
        };
        Some(ReorderRow { key: key.into(), title: title.into(), source: source.into(), pos: pos as i32, shown: a.shows(key) })
    });
    if let Some(new) = row_choices::update(&ui.get_home_row_choices(), rows.collect(), rebuild) {
        ui.set_home_row_choices(new);
    }
    ui.set_home_rows_custom(!a.hidden.is_empty() || order != keys(listed));
}

fn key_at(w: &AppWindow, pos: i32) -> Option<String> {
    row_choices::key_at(&w.global::<Prefs>().get_home_row_choices(), pos)
}

/// `a` with the row at `pos` of Settings' list turned on or off.
pub fn with_shown(w: &AppWindow, a: &Arrangement, pos: i32, shown: bool) -> Arrangement {
    let mut a = a.clone();
    if let Some(key) = key_at(w, pos) {
        a.set_shown(&key, shown);
    }
    a
}

/// `a` with the row at `from` of Settings' list moved to `to`.
pub fn with_moved(w: &AppWindow, a: &Arrangement, listed: &[Listed], from: i32, to: i32) -> Arrangement {
    let mut a = a.clone();
    if let (Some(key), Some(target)) = (key_at(w, from), key_at(w, to)) {
        move_row(&mut a, &keys(listed), &key, &target);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }

    fn row(key: &str) -> HomeRow {
        HomeRow { key: key.into(), wide: key == CONTINUE || key == NEXT_UP, ..Default::default() }
    }

    fn view(keys: &[&str], a: &Arrangement, offline: bool) -> Vec<String> {
        view_rows(keys.iter().map(|k| row(k)).collect(), a, &[], offline).iter().map(|r| r.key.to_string()).collect()
    }

    const ALL: [&str; 6] = [CONTINUE, NEXT_UP, "latest:a", "latest:b", TRENDING, POPULAR];

    #[test]
    fn nothing_saved_keeps_the_usual_order() {
        assert_eq!(view(&ALL, &Arrangement::default(), false), ALL);
    }

    #[test]
    fn a_row_that_goes_closes_before_it_is_taken_out() {
        let rows = |keys: &[&str]| keys.iter().map(|k| row(k)).collect::<Vec<_>>();
        let vec = VecModel::from(rows(&[CONTINUE, NEXT_UP, "latest:a"]));
        let shown = |vec: &VecModel<HomeRow>| vec.iter().map(|r| (r.key.to_string(), r.leaving)).collect::<Vec<_>>();
        let is = |key: &str, leaving| (key.to_string(), leaving);
        assert!(update(&vec, rows(&[NEXT_UP, "latest:a", "latest:b"])));
        assert_eq!(shown(&vec), [is(CONTINUE, true), is(NEXT_UP, false), is("latest:a", false), is("latest:b", false)]);
        // Back before it closed.
        assert!(!update(&vec, rows(&[CONTINUE, NEXT_UP, "latest:a", "latest:b"])));
        assert_eq!(shown(&vec)[0], is(CONTINUE, false));
        assert_eq!(vec.row_count(), 4);
        // Nothing in common: at once.
        assert!(!update(&vec, rows(&["downloads:shows"])));
        assert_eq!(shown(&vec), [is("downloads:shows", false)]);
    }

    #[test]
    fn favourites_come_before_the_libraries() {
        let rows = [CONTINUE, NEXT_UP, FAVOURITES, "latest:a", TRENDING];
        assert_eq!(view(&["latest:a", TRENDING, FAVOURITES, NEXT_UP, CONTINUE], &Arrangement::default(), false), rows);
        // An order saved before there were favourites.
        let a = Arrangement { order: k(&["latest:a", CONTINUE, NEXT_UP, AIRING, TRENDING]), hidden: Vec::new() };
        assert_eq!(view(&rows, &a, false), ["latest:a", CONTINUE, NEXT_UP, FAVOURITES, TRENDING]);
    }

    #[test]
    fn hidden_rows_keep_their_place() {
        let mut a = Arrangement::default();
        move_row(&mut a, &k(&ALL), ALL[3], ALL[1]);
        a.set_shown("latest:b", false);
        assert_eq!(view(&ALL, &a, false), [CONTINUE, NEXT_UP, "latest:a", TRENDING, POPULAR]);
        a.set_shown("latest:b", true);
        assert_eq!(view(&ALL, &a, false), [CONTINUE, "latest:b", NEXT_UP, "latest:a", TRENDING, POPULAR]);
    }

    #[test]
    fn home_places_a_new_library_as_settings_does() {
        // b is on top and off (so it never loads); c was added after b.
        let mut a = Arrangement::default();
        move_row(&mut a, &k(&ALL), "latest:b", CONTINUE);
        a.set_shown("latest:b", false);
        let listed = k(&[CONTINUE, NEXT_UP, "latest:a", "latest:b", "latest:c"]);
        assert_eq!(a.sorted(&listed)[..3], k(&["latest:b", "latest:c", CONTINUE]));
        let loaded = [CONTINUE, NEXT_UP, "latest:a", "latest:c"].map(row).to_vec();
        let shown: Vec<String> = view_rows(loaded, &a, &listed, false).iter().map(|r| r.key.to_string()).collect();
        assert_eq!(shown, ["latest:c", CONTINUE, NEXT_UP, "latest:a"]);
    }

    #[test]
    fn offline_puts_downloads_before_seerr() {
        let mut a = Arrangement::default();
        move_row(&mut a, &k(&ALL), ALL[4], ALL[0]);
        let rows = [CONTINUE, "downloads:shows", TRENDING];
        assert_eq!(view(&rows, &a, true), [CONTINUE, "downloads:shows", TRENDING]);
        assert_eq!(view(&[CONTINUE, "latest:a", TRENDING], &a, false), [TRENDING, CONTINUE, "latest:a"]);
    }

    #[test]
    fn seerr_line_and_big_stills_follow_the_order() {
        let draw = |a: &Arrangement| -> Vec<(i32, bool)> {
            view_rows(ALL.iter().map(|k| row(k)).collect(), a, &[], false).iter().map(|r| (r.lead, r.big)).collect()
        };
        let mut a = Arrangement::default();
        assert_eq!(draw(&a), [(0, true), (0, false), (0, false), (0, false), (2, false), (0, false)]);
        // Trending on top: no hairline, and Continue Watching keeps its big cards.
        move_row(&mut a, &k(&ALL), ALL[4], ALL[0]);
        assert_eq!(draw(&a)[..2], [(1, false), (0, true)]);
    }

    #[test]
    fn placeholders_match_the_first_rows() {
        let mut a = Arrangement::default();
        assert_eq!(skeleton(&a), [3, 4]);
        a.set_shown(CONTINUE, false);
        assert_eq!(skeleton(&a), [3, 0]);
        move_row(&mut a, &k(&ALL), ALL[2], ALL[0]);
        assert_eq!(skeleton(&a), [0, 3]);
        let mut a = Arrangement { order: k(&ALL), hidden: k(&ALL[..4]) };
        assert_eq!(skeleton(&a), [0]);
        a.hidden.extend(SEERR.map(|(k, _)| k.to_string()));
        a.set_shown(AIRING, false);
        assert_eq!(skeleton(&a), [0]);
        a.set_shown(FAVOURITES, false);
        assert!(skeleton(&a).is_empty());
    }
}
