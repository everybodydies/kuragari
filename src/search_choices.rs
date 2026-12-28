//! Settings > Home and Discover > Search results: the order of the sections
//! in Search, and whether AniList and Simkl have one each. The rules are in [`kuragari_core::search_sections`].

use kuragari_core::arrange::Arrangement;
use kuragari_core::search_sections::{self, Sources};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::{AppState, AppWindow, Prefs, ReorderRow, row_choices};

/// Search's sources now.
pub fn sources(w: &AppWindow) -> Sources {
    let (st, ui) = (w.global::<AppState>(), w.global::<Prefs>());
    let seerr = st.get_seerr_enabled() && ui.get_seerr_in_search();
    let simkl = st.get_simkl().connected;
    // MyAnimeList's anime are searched on AniList. It has only anime, which
    // can be on Simkl alone.
    let on = (st.get_anilist().connected && ui.get_anime_anilist()) || (st.get_mal().connected && ui.get_anime_mal());
    let anilist = st.get_anime_list() && (on || !simkl || !ui.get_anime_simkl());
    Sources { seerr, anilist, simkl, split: ui.get_search_split() }
}

/// Puts Search's sections in order.
pub fn arrange(w: &AppWindow, a: &Arrangement) {
    let keys: Vec<SharedString> = search_sections::places(a, sources(w).is_split()).iter().map(SharedString::from).collect();
    let st = w.global::<AppState>();
    // The same ones again would let the page start over.
    if !st.get_search_sections().iter().eq(keys.iter().cloned()) {
        st.set_search_sections(ModelRc::new(VecModel::from(keys)));
    }
}

/// Fills Settings' list with the sections there are now; `rebuild` as in
/// [`row_choices::update`].
pub fn show(w: &AppWindow, a: &Arrangement, rebuild: bool) {
    let ui = w.global::<Prefs>();
    let sources = sources(w);
    ui.set_search_can_split(sources.anilist && sources.simkl);
    let rows = search_sections::listed(a, sources).into_iter().enumerate().map(|(pos, s)| ReorderRow {
        key: s.key.into(),
        title: s.title.into(),
        source: s.source.into(),
        pos: pos as i32,
        shown: true,
    });
    if let Some(new) = row_choices::update(&ui.get_search_section_choices(), rows.collect(), rebuild) {
        ui.set_search_section_choices(new);
    }
    ui.set_search_sections_custom(search_sections::is_arranged(a, sources.is_split()));
}

/// `a` with the section at `from` moved to `to`.
pub fn with_moved(w: &AppWindow, a: &Arrangement, from: i32, to: i32) -> Arrangement {
    let rows = w.global::<Prefs>().get_search_section_choices();
    match (row_choices::key_at(&rows, from), row_choices::key_at(&rows, to)) {
        (Some(key), Some(target)) => search_sections::with_moved(a, sources(w), &key, &target),
        _ => a.clone(),
    }
}
