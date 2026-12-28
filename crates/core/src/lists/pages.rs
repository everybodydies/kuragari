//! The pages of a title from Seerr on AniList and Simkl.

use std::sync::Arc;

use trackers::simkl::{Catalog, LookupKind};

use super::EntryId;
use crate::anime_match::on_anilist;
use crate::my_list::AnimeOn;
use crate::tracking::{self, Host, Service, anime_mapper};

/// Which of a title's pages lead to the list editor. An anime that goes to one
/// place, or to both in one go, has one entry to edit: its first, as AniList's
/// comes first. Simkl's of an anime that is kept on AniList only isn't edited.
pub fn edited(pages: &[EntryId], anime: AnimeOn) -> Vec<EntryId> {
    let kept = pages.iter().copied().filter(|p| anime.on_simkl() || !matches!(p, EntryId::Simkl(Catalog::Anime, _)));
    kept.take(if anime.apart() { pages.len() } else { 1 }).collect()
}

/// Where the title with this TMDB id is on `services`. One that doesn't have
/// it, or doesn't answer, is left out.
pub async fn pages_of(app: &Arc<impl Host>, services: &[Service], tmdb: u32, movie: bool) -> Vec<EntryId> {
    let anilist = async {
        if !services.contains(&Service::AniList) {
            return None;
        }
        on_anilist(&anime_mapper(app).await?, tmdb, movie).map(EntryId::AniList)
    };
    let simkl = async {
        let client = tracking::simkl_client().filter(|_| services.contains(&Service::Simkl))?;
        let kind = if movie { LookupKind::Movie } else { LookupKind::Show };
        let found = client.find_tmdb(kind, u64::from(tmdb)).await.unwrap_or_else(|e| {
            log::warn!("looking for a title of Seerr's on Simkl: {e}");
            None
        });
        found.map(|(catalog, id)| EntryId::Simkl(catalog, id))
    };
    let (anilist, simkl) = tokio::join!(anilist, simkl);
    anilist.into_iter().chain(simkl).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_anime_kept_separately_has_two_entries_to_edit() {
        let both = [EntryId::AniList(7), EntryId::Simkl(Catalog::Anime, 5)];
        assert_eq!(edited(&both, AnimeOn::TOGETHER), &both[..1]);
        assert_eq!(edited(&both, AnimeOn::NOT_SIMKL), &both[..1]);
        assert_eq!(edited(&both, AnimeOn::SEPARATELY), both);
        // Without AniList's, as for everything that is no anime.
        assert_eq!(edited(&both[1..], AnimeOn::TOGETHER), &both[1..]);
        assert_eq!(edited(&both[1..], AnimeOn::NOT_SIMKL), []);
        assert_eq!(edited(&[EntryId::Simkl(Catalog::Tv, 5)], AnimeOn::NOT_SIMKL), [EntryId::Simkl(Catalog::Tv, 5)]);
        assert_eq!(edited(&[], AnimeOn::TOGETHER), []);
    }
}
