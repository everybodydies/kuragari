//! The collection a film is in: the library's films of it, and those Seerr
//! can get.

use jellyfin::{Client, Item, ItemKind};
use seerr::{MediaStatus, SearchResult};

use crate::again::note;
use crate::cards::{CardData, poster_card};
use crate::people::tmdb_of;

const POSTER_W: u32 = 342;
/// Films looked up in the library one by one at most.
const LOOKUP_MAX: usize = 6;

/// One film of the collection row.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// In the library.
    Library(Box<Item>),
    /// Known to Seerr but not in the library.
    Missing { tmdb: u64, title: String, year: Option<i32>, poster: Option<String>, status: &'static str },
}

/// The collection's films in Seerr's (release) order when Seerr knows the
/// collection, else the box set's. Films the library has (matched by TMDB
/// id) open; the rest can be requested.
fn merge_parts(library: Vec<Item>, seerr: Option<&[SearchResult]>, standing: impl Fn(&SearchResult) -> &'static str) -> Vec<Part> {
    let Some(parts) = seerr.filter(|p| !p.is_empty()) else {
        return library.into_iter().map(|i| Part::Library(Box::new(i))).collect();
    };
    let mut library = library;
    let mut out: Vec<Part> = Vec::new();
    for p in parts {
        if let Some(pos) = library.iter().position(|i| tmdb_of(i) == Some(p.tmdb_id)) {
            out.push(Part::Library(Box::new(library.remove(pos))));
        } else if !matches!(p.status, MediaStatus::Available | MediaStatus::PartiallyAvailable) {
            out.push(Part::Missing {
                tmdb: p.tmdb_id,
                title: p.title.clone(),
                year: p.year,
                poster: p.poster_path.clone(),
                status: standing(p),
            });
        }
        // Available but not found in the library: left out rather than
        // offered as a request that would be refused.
    }
    // Films added to the box set by hand, which TMDB doesn't list.
    out.extend(library.into_iter().map(|i| Part::Library(Box::new(i))));
    out
}

/// The collection a film is in.
pub struct Collection {
    pub name: String,
    pub parts: Vec<Part>,
    /// The card of each of `parts`.
    pub cards: Vec<CardData>,
}

/// The films of the collection `item` is in, `None` when neither the server
/// nor Seerr knows of one. `tmdb`: the film's id there.
pub async fn fetch(
    client: &Client,
    seerr: Option<seerr::Client>,
    item: &Item,
    tmdb: Option<u64>,
    standing: impl Fn(&SearchResult) -> &'static str,
) -> Option<Collection> {
    let jf_side = async {
        let sets = match client.collections_of(item).await {
            Ok(s) => s,
            Err(e) => {
                log::info!("collections of {}: {e}", item.name);
                note(&e);
                return None;
            }
        };
        // Prefer the set that is the movie's TMDB collection.
        let want = item.provider_id("TmdbCollection").map(str::to_owned);
        let set = sets
            .iter()
            .find(|s| want.is_some() && s.provider_id("Tmdb").map(str::to_owned) == want)
            .or_else(|| sets.first())?
            .clone();
        let items = client.collection_items(&set.id).await.inspect_err(note).ok()?;
        Some((set.name.clone(), items))
    };
    let seerr_side = async {
        let (c, tmdb) = (seerr?, tmdb?);
        let details = c.movie_details(tmdb).await.inspect_err(note).ok()?;
        let r = details.collection?;
        c.collection(r.id).await.inspect_err(note).ok()
    };
    let (jf, sr) = tokio::join!(jf_side, seerr_side);
    let (jf_name, jf_items) = jf.unwrap_or_default();
    let mut library = jf_items;

    // Films Seerr calls available that the box set lacks: find them by name.
    if let Some(sr) = &sr {
        let unmatched: Vec<&SearchResult> = sr
            .parts
            .iter()
            .filter(|p| matches!(p.status, MediaStatus::Available | MediaStatus::PartiallyAvailable))
            .filter(|p| !library.iter().any(|i| tmdb_of(i) == Some(p.tmdb_id)))
            .take(LOOKUP_MAX)
            .collect();
        for p in unmatched {
            if p.tmdb_id == tmdb.unwrap_or(0) {
                library.push(item.clone());
                continue;
            }
            if let Ok(found) = client.search(&p.title, 10).await.inspect_err(note)
                && let Some(hit) = found.into_iter().find(|i| i.kind == ItemKind::Movie && tmdb_of(i) == Some(p.tmdb_id))
            {
                library.push(hit);
            }
        }
    }
    let parts = merge_parts(library, sr.as_ref().map(|c| c.parts.as_slice()), standing);
    let name = if !jf_name.is_empty() { jf_name } else { sr.map(|c| c.name).unwrap_or_default() };
    let cards = parts
        .iter()
        .map(|p| match p {
            Part::Library(i) => poster_card(client, i),
            Part::Missing { tmdb, title, year, poster, .. } => CardData {
                id: format!("movie:{tmdb}"),
                kind: "request",
                title: title.clone(),
                subtitle: year.map(|y| y.to_string()).unwrap_or_default(),
                image_url: poster.as_deref().map(|p| seerr::poster_url(p, POSTER_W)),
                progress: 0.0,
                played: false,
                unplayed: 0,
                ..Default::default()
            },
        })
        .collect();
    Some(Collection { name, parts, cards })
}

impl Collection {
    /// Leaves only the library's films (missing ones are off in Settings).
    pub fn drop_missing(&mut self) {
        self.parts.retain(|p| matches!(p, Part::Library(_)));
        self.cards.retain(|c| c.kind != "request");
    }

    /// "2 of 3 in your library" when some are missing, else "3 movies".
    pub fn note(&self) -> String {
        let have = self.parts.iter().filter(|p| matches!(p, Part::Library(_))).count();
        if have == self.parts.len() { format!("{have} movies") } else { format!("{have} of {} in your library", self.parts.len()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_merge() {
        let movie = |id: &str, tmdb: &str| Item {
            id: id.into(),
            kind: ItemKind::Movie,
            provider_ids: [("Tmdb".to_owned(), tmdb.to_owned())].into_iter().collect(),
            ..Default::default()
        };
        let part = |tmdb: u64, status: MediaStatus, requested: bool| SearchResult {
            media_type: seerr::MediaType::Movie,
            tmdb_id: tmdb,
            title: format!("Part {tmdb}"),
            year: Some(2000),
            overview: String::new(),
            poster_path: None,
            backdrop_path: None,
            vote_average: None,
            status,
            requested,
            release_date: None,
            jellyfin_id: None,
        };
        let standing = |r: &SearchResult| crate::requests::standing(r, &crate::requests::Held::new());
        let library = vec![movie("b", "2"), movie("a", "1"), movie("x", "99")];
        let parts = vec![
            part(1, MediaStatus::Available, false),
            part(2, MediaStatus::Available, false),
            part(3, MediaStatus::Unknown, false),
            part(4, MediaStatus::Pending, false),
            part(5, MediaStatus::Available, false),
        ];
        let merged = merge_parts(library.clone(), Some(&parts), standing);
        let ids: Vec<String> = merged
            .iter()
            .map(|p| match p {
                Part::Library(i) => i.id.clone(),
                Part::Missing { tmdb, status, .. } => format!("{tmdb}{}", if *status == "requested" { "r" } else { "" }),
            })
            .collect();
        // Seerr's order; 5 is available elsewhere, so left out; the hand-added
        // film comes last.
        assert_eq!(ids, ["a", "b", "3", "4r", "x"]);

        let only_library = merge_parts(library, None, standing);
        assert_eq!(only_library.len(), 3);

        // Missing films turned off in Settings: Seerr's order stays, and
        // each film keeps its own card.
        let cards = merged
            .iter()
            .map(|p| {
                let (id, kind) = match p {
                    Part::Library(i) => (i.id.clone(), "movie"),
                    Part::Missing { tmdb, .. } => (tmdb.to_string(), "request"),
                };
                CardData {
                    id,
                    kind,
                    title: String::new(),
                    subtitle: String::new(),
                    image_url: None,
                    progress: 0.0,
                    played: false,
                    unplayed: 0,
                    ..Default::default()
                }
            })
            .collect();
        let mut data = Collection { name: String::new(), parts: merged, cards };
        assert_eq!(data.note(), "3 of 5 in your library");
        data.drop_missing();
        let ids: Vec<&str> = data.cards.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "x"]);
        assert_eq!(data.note(), "3 movies");
    }
}
