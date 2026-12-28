//! An anime's entry on the other service: the page of one from AniList links
//! to it on Simkl and says where it stands there, and one of Simkl's opens as
//! AniList's page.
//!
//! A correction made with Fix match comes first, then the id the services
//! have for each other's entry. They don't cut a show up the same way:
//! AniList often splits one that Simkl keeps in one piece. Then it is the
//! closest entry, and a line on AniList's page says so ([`note`]).

use std::collections::HashMap;
use std::sync::Mutex;

use kuragari_core::lists::parts::{self, Part};
use kuragari_core::my_list;
use trackers::simkl::{Catalog, Client, LookupKind};

use crate::app::AppRef;
use crate::lists::LoadedAnime;
use crate::match_fixes;
use crate::tracking::Service;

/// The entry on Simkl of an AniList page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ToSimkl {
    pub to: (Catalog, u64),
    /// It isn't the same entry, but the one nearest to it.
    pub closest: bool,
}

/// An AniList page, and what else leads to its entry on Simkl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FromAniList {
    pub id: u64,
    pub movie: bool,
    pub prequel: Option<u64>,
    /// Whether TMDB has it as a film, and its id there.
    pub tmdb: Option<(bool, u64)>,
}

/// The entry on AniList of a Simkl page, as far as Simkl says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ToAniList {
    pub from: (Catalog, u64),
    pub to: u64,
    /// Episodes of Simkl's entry; `None` when they needn't be compared.
    pub episodes: Option<u32>,
}

/// How an AniList page came to open for a title of Simkl's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Found {
    simkl: (Catalog, u64),
    note: &'static str,
}

/// By the id of AniList's page.
static FOUND: Mutex<Option<HashMap<String, Found>>> = Mutex::new(None);

fn found<T>(f: impl FnOnce(&mut HashMap<String, Found>) -> T) -> T {
    f(FOUND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// What `page` says about how it was found.
pub(crate) fn note(page: &str) -> &'static str {
    found(|f| f.get(page).map_or("", |f| f.note))
}

/// Simkl's entry that `page` opened for, which has more parts than this one.
pub(crate) fn whole(page: &str) -> Option<(Catalog, u64)> {
    found(|f| f.get(page).filter(|f| !f.note.is_empty()).map(|f| f.simkl))
}

/// `page` opens for `simkl`, with a line about that or `""`.
pub(crate) fn opened_as(page: String, simkl: (Catalog, u64), note: &'static str) {
    found(|f| f.insert(page, Found { simkl, note }));
}

/// `page` was opened another way: it needs no line.
pub(crate) fn opened(page: &str) {
    found(|f| f.remove(page));
}

// ----- Finding it ----------------------------------------------------------------------

/// The entry of an AniList page on Simkl: by a correction, by an id Simkl
/// has for it, or else the nearest one, which is that of the season before
/// it, or the show's.
pub(crate) async fn to_simkl(simkl: &Client, anilist: Option<&trackers::anilist::Client>, page: FromAniList) -> trackers::Result<Option<ToSimkl>> {
    let at = |to, closest| ToSimkl { to, closest };
    // The kind only tells TMDB's ids apart.
    let show = LookupKind::Show;
    if let Some((id, wider)) = match_fixes::with(|f| f.simkl_for_anilist(page.id, page.movie)) {
        return Ok(simkl.find(show, "simkl", id).await?.map(|to| at(to, wider)));
    }
    match my_list::on_simkl(simkl, anilist, page.id).await {
        Ok(Some(to)) => return Ok(Some(at(to, false))),
        Ok(None) => {}
        Err((Service::Simkl, e)) => return Err(e),
        Err((Service::AniList | Service::MyAnimeList, e)) => log::info!("the MyAnimeList id of an anime: {e}"),
    }
    if let Some(id) = page.prequel
        && let Some(to) = simkl.find(show, "anilist", id).await?
    {
        return Ok(Some(at(to, true)));
    }
    let Some((movie, id)) = page.tmdb else { return Ok(None) };
    let kind = if movie { LookupKind::Movie } else { show };
    Ok(simkl.find(kind, "tmdb", id).await?.map(|to| at(to, true)))
}

/// The AniList entry of a title of Simkl's whose page names `anilist`.
pub(crate) fn to_anilist(from: (Catalog, u64), movie: bool, anilist: Option<u64>, episodes: Option<u32>) -> Option<ToAniList> {
    match match_fixes::with(|f| f.anilist_for_simkl(from.1, movie)) {
        Some(to) => Some(ToAniList { from, to, episodes: None }),
        None => anilist.map(|to| ToAniList { from, to, episodes }),
    }
}

/// A page on AniList; read again only if it isn't kept.
async fn part(app: &AppRef, id: u64) -> Result<(Part, Option<LoadedAnime>), String> {
    if let Some(kept) = crate::lists::anime_part(id) {
        return Ok((kept, None));
    }
    let page = crate::lists::read_anime(app, id).await?;
    Ok((page.part(), Some(page)))
}

/// The page on AniList of a title of Simkl's, with a line for it: the part of
/// the show the user is at, if AniList has it in parts.
pub(crate) async fn read_anilist(app: &AppRef, hop: ToAniList) -> Result<(u64, Option<LoadedAnime>, &'static str), String> {
    let (first, page) = part(app, hop.to).await?;
    let watched = async {
        let watched = match crate::tracking::simkl_client() {
            Some(c) => c.progress(hop.from.0, hop.from.1).await.map_or(0, |p| p.episodes.iter().filter(|e| e.watched).count()),
            None => 0,
        };
        // Simkl may not list each episode, or not answer: the list has their number.
        watched.max(crate::lists::simkl_progress(hop.from.0, hop.from.1) as usize)
    };
    Ok(parts::at_users((hop.to, first, page), hop.episodes, watched, |id| part(app, id)).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    const YOUR_PART: &str = "This is the one you're at.";
    const FIRST_PART: &str = "This is the first.";

    #[test]
    fn a_line_goes_when_the_page_is_opened_again() {
        let simkl = (Catalog::Anime, 5);
        opened_as("al:987654".into(), simkl, YOUR_PART);
        assert_eq!((note("al:987654"), whole("al:987654")), (YOUR_PART, Some(simkl)));
        opened("al:987654");
        assert_eq!(note("al:987654"), "");
        opened_as("al:987654".into(), simkl, FIRST_PART);
        opened_as("al:987654".into(), simkl, "");
        assert_eq!((note("al:987654"), whole("al:987654")), ("", None), "this time it is the same entry");
    }
}
