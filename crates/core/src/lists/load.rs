//! Reads one service's lists.

use std::collections::HashSet;
use std::sync::Arc;

use trackers::anilist::{ListEntry, Refresh};
use trackers::simkl::Catalog;

use super::{ANILIST_NOT_CONNECTED, LibHit, LibraryIndex, Request, Row, SIMKL_NOT_CONNECTED, Target, library::known_library, library_by_season, lists_library_error, put_waiting, row_of, rows_of, simkl, tracker_error};
use crate::tracking::{self, Host, ListTitle, Service};

pub struct Fetched {
    /// The user's name there.
    pub user: String,
    pub rows: Vec<Row>,
    /// What couldn't be matched, as a sentence, or "".
    pub note: String,
}

#[derive(Debug)]
pub enum LoadError {
    NotConnected(Service),
    SignedOut,
    Jellyfin(jellyfin::Error),
    Tracker(Service, trackers::Error),
}

impl LoadError {
    /// `device`: see [`crate::errors`].
    pub fn text(&self, device: &str) -> String {
        match self {
            LoadError::NotConnected(Service::AniList | Service::MyAnimeList) => ANILIST_NOT_CONNECTED.into(),
            LoadError::NotConnected(Service::Simkl) => SIMKL_NOT_CONNECTED.into(),
            LoadError::SignedOut => "Sign in to Jellyfin first.".into(),
            LoadError::Jellyfin(e) => lists_library_error(e, device),
            LoadError::Tracker(service, e) => tracker_error(*service, e, device),
        }
    }
}

/// The user's lists on `service` (AniList's with MyAnimeList's), matched to the library, with the changes
/// that still wait for it: it answers, so those go out now. `again` asks the
/// service whatever was kept, and also reads the library anew; `favourite`:
/// see [`library_index`].
pub async fn fetch(app: &Arc<impl Host>, service: Service, again: bool, favourite: impl Fn(&LibHit) -> bool) -> Result<Fetched, LoadError> {
    let mut fetched = match service {
        Service::AniList | Service::MyAnimeList => fetch_anilist(app, again, favourite).await,
        Service::Simkl => fetch_simkl(app, again, favourite).await,
    }?;
    // The others may not have answered.
    let answered = if service == Service::Simkl { service } else { tracking::anime_service() };
    if service == Service::Simkl {
        put_waiting(&mut fetched.rows, tracking::waiting_changes(app.store(), service));
    }
    tracking::service_answers(app, answered);
    Ok(fetched)
}

/// The AniList lists as they were last known, also from before the app was
/// closed, with the changes that wait. AniList isn't asked. `None` if they
/// aren't known. Simkl's own answer already starts from what was kept.
pub async fn last_known(app: &Arc<impl Host>, favourite: impl Fn(&LibHit) -> bool) -> Option<Fetched> {
    let anilist = tracking::anilist_client()?.last_known();
    let viewer = anilist.viewer().await.ok()?;
    let entries = anilist.anime_list(viewer.id).await.ok()?;
    let jf = app.jf()?;
    let (library, mapper) = tokio::join!(known_library(&jf, favourite), tracking::anime_mapper(app));
    // With the episodes noted so far: reading more would hold up these lists.
    Some(anilist_lists(app, viewer.name, entries, &library?, mapper.as_ref()))
}

async fn fetch_anilist(app: &Arc<impl Host>, again: bool, favourite: impl Fn(&LibHit) -> bool) -> Result<Fetched, LoadError> {
    if again {
        tracking::refresh_anilist(Refresh::Own);
    }
    let anilist = tracking::anilist_client().ok_or(LoadError::NotConnected(Service::AniList))?;
    let failed = |e| LoadError::Tracker(tracking::anime_service(), e);
    let jf = app.jf().ok_or(LoadError::SignedOut)?;
    let (viewer, library) = tokio::join!(anilist.viewer(), library_by_season(app, &jf, again, favourite));
    let viewer = viewer.map_err(failed)?;
    let (library, mapper, away) = or_without(library)?;
    let entries = anilist.anime_list(viewer.id).await.map_err(failed)?;
    let mut lists = anilist_lists(app, viewer.name, entries, &library, mapper.as_ref());
    if away {
        lists.note = LIBRARY_AWAY.into();
        unchecked(&mut lists.rows);
    }
    Ok(lists)
}

/// Said over a list while the library was never read and can't be.
const LIBRARY_AWAY: &str = "Kuragari can't check what is in your library until Jellyfin is back.";

/// Nothing says that they are missing, so none is offered for a request.
fn unchecked(rows: &mut [Row]) {
    rows.iter_mut().for_each(|r| r.unchecked = true);
}

/// The library, or an empty one while the server is away: the lists come from
/// other services. `true`: it is the empty one, and is asked for again.
#[allow(clippy::type_complexity)]
fn or_without(
    read: Result<(LibraryIndex, Option<animemap::Mapper>), jellyfin::Error>,
) -> Result<(LibraryIndex, Option<animemap::Mapper>, bool), LoadError> {
    match read {
        Ok((library, mapper)) => Ok((library, mapper, false)),
        Err(e) if e.is_away() && !e.is_certificate() => {
            log::info!("the lists without the library: {e}");
            crate::again::note(&e);
            Ok((LibraryIndex::default(), None, true))
        }
        Err(e) => Err(LoadError::Jellyfin(e)),
    }
}

/// With the changes that wait for either of the anime services.
fn anilist_lists(app: &Arc<impl Host>, user: String, entries: Vec<ListEntry>, library: &LibraryIndex, mapper: Option<&animemap::Mapper>) -> Fetched {
    let note = match mapper {
        Some(_) => String::new(),
        None => "Some series may be listed as not in your library because Kuragari couldn't check them all. Series with an AniList link on your server are matched.".into(),
    };
    let from_mal: HashSet<u64> = entries.iter().filter(|e| e.is_from_mal()).map(|e| e.media.id).collect();
    let mut rows = rows_of(entries, library, mapper);
    for service in tracking::anime_services() {
        let mut waiting = tracking::waiting_changes(app.store(), service);
        if service == Service::MyAnimeList {
            // What shows AniList's entry stays as it is there.
            waiting.retain(|(title, _)| matches!(title, ListTitle::MyAnimeList(id) if from_mal.contains(id)));
        }
        put_waiting(&mut rows, waiting);
    }
    Fetched { user, rows, note }
}

async fn fetch_simkl(app: &Arc<impl Host>, again: bool, favourite: impl Fn(&LibHit) -> bool) -> Result<Fetched, LoadError> {
    let client = tracking::simkl_client().ok_or(LoadError::NotConnected(Service::Simkl))?;
    let jf = app.jf().ok_or(LoadError::SignedOut)?;
    let anilist = tracking::anilist_client();
    let (read, library) = tokio::join!(simkl::read(app.store(), &client, anilist.as_ref()), library_by_season(app, &jf, again, favourite));
    let (user, items) = read.map_err(|e| LoadError::Tracker(Service::Simkl, e))?;
    let (library, mapper, away) = or_without(library)?;
    let note = if away {
        LIBRARY_AWAY.into()
    } else if mapper.is_none() && items.iter().any(|i| i.catalog == Catalog::Anime) {
        "Some anime may be listed as not in your library because Kuragari couldn't check them all.".into()
    } else {
        String::new()
    };
    let mut rows: Vec<Row> = items.into_iter().map(|i| row_of(i, &library, mapper.as_ref())).collect();
    if away {
        unchecked(&mut rows);
    }
    Ok(Fetched { user, rows, note })
}

/// Keeps what is known of the requests in `old`, for rows read again.
pub fn keep_requests(rows: &mut [Row], old: &[Row]) {
    let old: std::collections::HashMap<_, _> = old.iter().map(|r| (r.entry, r)).collect();
    for r in rows {
        let Some(o) = old.get(&r.entry) else { continue };
        r.request = o.request;
        r.target.or_known(&o.target);
    }
}

/// How a title starts out: requested when its request is still held here
/// (Seerr isn't asked about list titles). `held`: whether the one for it is.
pub fn first_request(target: &Target, held: impl Fn(&Target) -> bool) -> Request {
    if held(target) { Request::Requested } else { Request::Missing }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_show_without_a_server_that_is_away() {
        let (library, mapper, away) = or_without(Err(jellyfin::Error::NotRemembered)).unwrap_or_else(|_| panic!("the lists failed"));
        assert!(library.hits.is_empty() && mapper.is_none() && away);
        // Any other failure has to be said.
        assert!(matches!(or_without(Err(jellyfin::Error::Unauthorized)), Err(LoadError::Jellyfin(jellyfin::Error::Unauthorized))));
        let (.., away) = or_without(Ok((LibraryIndex::default(), None))).unwrap_or_else(|_| panic!("the library was read"));
        assert!(!away);
    }
}
