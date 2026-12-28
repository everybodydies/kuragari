//! Which Jellyfin library a show or movie is in, for settings made per
//! library. Kept in the store, so a download played offline still gets its
//! library's languages.

use jellyfin::{Item, ItemKind};
use store::Store;

use crate::browse::collection_kind;

const KEY_PREFIX: &str = "library.";

/// A Jellyfin library as its user sees it.
#[derive(Debug, Clone)]
pub struct LibraryView {
    pub id: String,
    pub name: String,
    /// "tvshows", "movies", ... ([`collection_kind`]).
    pub kind: String,
    /// Several libraries of this kind shown as one (a display setting in
    /// Jellyfin), with an id that isn't any of theirs.
    pub grouped: bool,
}

impl From<&Item> for LibraryView {
    fn from(v: &Item) -> Self {
        Self { id: v.id.clone(), name: v.name.clone(), kind: collection_kind(v).into(), grouped: v.kind == ItemKind::UserView }
    }
}

/// All episodes of a show share its library.
pub fn subject(item: &Item) -> &str {
    item.series_id.as_deref().filter(|id| !id.is_empty()).unwrap_or(&item.id)
}

/// The library that [`keep`] last noted for `item`.
pub fn kept(store: &Store, item: &Item) -> Option<String> {
    store.get(&format!("{KEY_PREFIX}{}", subject(item))).ok().flatten()
}

pub fn keep(store: &Store, item: &Item, library: &str) {
    if let Err(e) = store.set(&format!("{KEY_PREFIX}{}", subject(item)), &library) {
        log::warn!("couldn't save the library of {}: {e}", item.id);
    }
}

/// The library of `libraries` that shows `item`, by the item's `ancestors`.
pub fn library_of(item: &Item, ancestors: &[Item], libraries: &[LibraryView]) -> Option<String> {
    let folder = library_among(ancestors)?;
    // A mixed library's shows and movies are grouped with their own.
    let kind = match collection_kind(folder) {
        "mixed" if item.kind == ItemKind::Episode => "tvshows",
        "mixed" if item.kind == ItemKind::Movie => "movies",
        kind => kind,
    };
    Some(shown_among(libraries, &folder.id, kind).to_owned())
}

/// The library among an item's ancestors.
fn library_among(ancestors: &[Item]) -> Option<&Item> {
    ancestors.iter().find(|a| matches!(a.kind, ItemKind::CollectionFolder | ItemKind::UserView))
}

/// The library shown to the user that holds library folder `id`: itself, or
/// the group it's shown in.
fn shown_among<'a>(libraries: &'a [LibraryView], id: &'a str, kind: &str) -> &'a str {
    if libraries.iter().any(|l| l.id == id) {
        return id;
    }
    libraries.iter().find(|l| l.grouped && l.kind == kind).map_or(id, |l| &l.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, kind: ItemKind, series: Option<&str>) -> Item {
        Item { id: id.into(), kind, series_id: series.map(Into::into), ..Item::default() }
    }

    #[test]
    fn episodes_share_their_shows_library() {
        let store = Store::open_in_memory().unwrap();
        keep(&store, &item("e1", ItemKind::Episode, Some("s1")), "anime");
        assert_eq!(kept(&store, &item("e2", ItemKind::Episode, Some("s1"))).as_deref(), Some("anime"));
        assert_eq!(kept(&store, &item("s1", ItemKind::Series, None)).as_deref(), Some("anime"));
        assert_eq!(kept(&store, &item("e1", ItemKind::Episode, Some(""))), None);
        assert_eq!(subject(&item("m1", ItemKind::Movie, None)), "m1");
    }

    #[test]
    fn finds_the_library_folder() {
        let up = [
            item("season", ItemKind::Season, None),
            item("series", ItemKind::Series, None),
            item("disk", ItemKind::Folder, None),
            item("anime", ItemKind::CollectionFolder, None),
            item("root", ItemKind::AggregateFolder, None),
        ];
        let episode = item("e1", ItemKind::Episode, Some("s1"));
        assert_eq!(library_of(&episode, &up, &[]).as_deref(), Some("anime"));
        assert!(library_of(&episode, &up[..3], &[]).is_none());
        // A mixed one, shown in the group of all shows.
        let group = LibraryView { id: "all".into(), name: "Shows".into(), kind: "tvshows".into(), grouped: true };
        assert_eq!(library_of(&episode, &up, std::slice::from_ref(&group)).as_deref(), Some("all"));
        assert_eq!(library_of(&item("m1", ItemKind::Movie, None), &up, &[group]).as_deref(), Some("anime"));
    }

    #[test]
    fn grouped_libraries() {
        let lib = |id: &str, kind: &str, grouped| LibraryView { id: id.into(), name: id.into(), kind: kind.into(), grouped };
        let libs = [lib("films", "movies", false), lib("all-shows", "tvshows", true)];
        assert_eq!(shown_among(&libs, "films", "movies"), "films");
        assert_eq!(shown_among(&libs, "anime", "tvshows"), "all-shows");
        // One hidden from Home isn't part of an ordinary library.
        assert_eq!(shown_among(&libs, "old-films", "movies"), "old-films");
    }
}
