//! My list: the AniList, MyAnimeList and Simkl lists in one. Which entries are the same
//! anime is up to [`kuragari_core::my_list`], and what shows of them to
//! [`kuragari_core::lists::one_list`]; such a pair shows as AniList
//! has it, and what the two say apart is on the title's page. Each service
//! is still read on its own, so one of them can be down while the other's
//! titles show.

use kuragari_core::my_list::{self, SimklAnime, linked};

use kuragari_core::lists::editor;

use super::*;

/// Whose lists show: the menu's From. `None` for both.
fn from(menu: &Menu) -> Option<crate::tracking::Service> {
    match menu.one("from") {
        "anilist" => Some(crate::tracking::Service::AniList),
        "simkl" => Some(crate::tracking::Service::Simkl),
        _ => None,
    }
}

/// Whether one change is for Simkl's entry of an anime and the one on the
/// anime lists.
pub(super) fn together() -> bool {
    crate::prefs::get().anime_on.together && on_both()
}

/// Whether anime is on the anime lists and on Simkl.
pub(super) fn on_both() -> bool {
    let on = crate::prefs::get().anime_on.among(crate::tracking::connected_services());
    on.on_anime_list() && on.on_simkl() && Service::ALL.into_iter().all(Service::connected)
}

/// The anime on the user's Simkl lists, as they are loaded or else kept.
fn on_simkl(app: &AppRef) -> Vec<SimklAnime> {
    let loaded = Service::Simkl.lists().state.lock().ok().and_then(|s| Some(s.as_ref()?.rows.iter().filter_map(simkl_anime).collect()));
    loaded.unwrap_or_else(|| editor::kept_anime(&app.store))
}

/// The entry on the user's Simkl lists that is AniList's `anilist`. As on the
/// list, one that others claim too is the first one's.
pub(super) fn simkl_of(app: &AppRef, anilist: u64) -> Option<EntryId> {
    editor::simkl_of(&on_simkl(app), anilist)
}

/// AniList's `anilist` on the user's Simkl lists: `Some(None)` when it is on
/// none, `None` while they aren't loaded.
pub(super) fn on_simkl_list(anilist: u64) -> Option<Option<Row>> {
    let state = Service::Simkl.lists().state.lock().ok()?;
    let rows = &state.as_ref()?.rows;
    let listed: Vec<SimklAnime> = rows.iter().filter_map(simkl_anime).collect();
    let pairs = crate::match_fixes::with(|f| linked(f, &HashSet::from([anilist]), &listed));
    let id = pairs.into_keys().next().map(|id| EntryId::Simkl(Catalog::Anime, id));
    Some(id.and_then(|id| rows.iter().find(|r| r.entry == id).cloned()))
}

/// `entry` on the user's Simkl lists.
pub(super) fn simkl_row(entry: EntryId) -> Option<Row> {
    let state = Service::Simkl.lists().state.lock().ok()?;
    state.as_ref()?.rows.iter().find(|r| r.entry.same(entry)).cloned()
}

/// Episodes watched of a title of Simkl's, as far as the loaded lists say.
pub(crate) fn simkl_progress(catalog: Catalog, id: u64) -> u32 {
    simkl_row(EntryId::Simkl(catalog, id)).map_or(0, |r| r.progress)
}

/// The AniList entry of a Simkl title, if that is anime and Simkl or a
/// correction says which it is.
pub(super) fn anilist_of(app: &AppRef, entry: EntryId) -> Option<u64> {
    let EntryId::Simkl(_, id) = entry else { return None };
    let listed = on_simkl(app).into_iter().find(|a| EntryId::Simkl(Catalog::Anime, a.id).same(entry));
    match listed {
        Some(anime) => crate::match_fixes::with(|f| my_list::anilist_of(f, anime)),
        // Not on a list: what its page says.
        None => crate::titles::hop(&EntryId::Simkl(Catalog::Anime, id).card_id()).map(|h| h.to),
    }
}

/// What is loaded of the user's lists, for the search: also what the menu
/// hides. With the services it is from.
pub(super) fn loaded() -> (Vec<Row>, Vec<Service>) {
    let listed = |service: Service| {
        let state = service.lists().state.lock().ok()?;
        let listed = Some(listed(state.as_ref()?));
        Some((service, Source { service: service.tracked(), listed, error: String::new(), waiting: 0 }))
    };
    let (from, sources): (Vec<Service>, Vec<Source>) = services().into_iter().filter_map(listed).unzip();
    (one_list(sources, None, service::anime_on()).map(|l| l.rows).unwrap_or_default(), from)
}

fn listed(l: &Loaded) -> Listed {
    Listed { user: l.user.clone(), rows: l.rows.clone(), note: l.note.clone(), at: l.at.clone() }
}

/// `None` while there is nothing to show, also while the first answer of a
/// second service is still to come: its titles would push the others around.
pub(super) fn showing(app: &AppRef) -> Option<Showing> {
    let services = services();
    if services.iter().any(|s| !s.lists().loaded() && s.lists().loading()) {
        return None;
    }
    let mut sources = Vec::new();
    for service in services {
        let lists = service.lists();
        let state = lists.state.lock().ok()?;
        let listed = state.as_ref().map(listed);
        let waiting = crate::tracking::waiting_count(&app.store, service.tracked());
        sources.push(Source { service: service.tracked(), listed, error: lists.error(), waiting });
    }
    let OneList { rows, summary, trouble } = one_list(sources, service::with_menu(|m| from(m)), service::anime_on())?;
    Some(Showing { rows, summary, trouble })
}
