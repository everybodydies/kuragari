//! Search without the server: finds what's downloaded by title and builds
//! the result cards. `library.rs` decides when Search uses it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use jellyfin::ItemKind;
use kuragari_core::downloads::{Hit, find};
use slint::{ComponentHandle, Image, Model};

use crate::app::AppRef;
use crate::downloads::{self, Entry};
use crate::library::{SearchScope, join, search_subtitle};
use crate::{AppState, AppWindow, Card, DownloadGroup, download_info};

thread_local! {
    /// The last search's shows and movies, for their posters: the next one,
    /// a letter later, mostly needs the same.
    static LAST: RefCell<Vec<DownloadGroup>> = const { RefCell::new(Vec::new()) };
    /// The same for its episodes: their shows' own posters.
    static SHOW_POSTERS: RefCell<HashMap<String, Image>> = RefCell::default();
}

/// "Series · 6 episodes", "Movie · 2023".
fn title_subtitle(entries: &[&Entry]) -> String {
    match entries {
        [e, ..] if e.item.kind != ItemKind::Episode => {
            search_subtitle("movie", &e.item.production_year.map(|y| y.to_string()).unwrap_or_default())
        }
        [_] => search_subtitle("series", "1 episode"),
        _ => search_subtitle("series", &format!("{} episodes", kuragari_core::lists::about::thousands(entries.len()))),
    }
}

/// The finished downloads that match `query`, as cards for Search.
pub fn cards(app: &AppRef, w: &AppWindow, query: &str, scope: SearchScope) -> Vec<Card> {
    let list = downloads::playable_offline();
    let hits = find(&list, query, scope.movies, scope.shows, |series| download_info::original_title(app, series));

    // The shows and movies the hits are about, with the posters that are
    // loaded already: by Downloads (its cards may be filtered) or by the
    // last search.
    let key_of = |hit: &Hit| match hit {
        Hit::Title(key) => key.clone(),
        Hit::Episode(i) => downloads::group_key(&list[*i].item),
    };
    let keys: Vec<String> = hits.iter().map(key_of).collect();
    let about: Vec<Entry> = list.iter().filter(|e| keys.contains(&downloads::group_key(&e.item))).cloned().collect();
    let st = w.global::<AppState>();
    let mut loaded: Vec<DownloadGroup> = st.get_download_shows().iter().chain(st.get_download_movies().iter()).collect();
    loaded.extend(LAST.take());
    let (shows, movies) = downloads::groups_of(&about, &HashSet::new(), &loaded);
    let groups: Vec<DownloadGroup> = shows.into_iter().chain(movies).collect();
    LAST.set(groups.clone());

    let before = SHOW_POSTERS.take();
    let mut posters: HashMap<String, Image> = HashMap::new();
    let cards = hits
        .iter()
        .zip(&keys)
        .filter_map(|(hit, key)| {
            let g = groups.iter().find(|g| g.id == key.as_str())?;
            Some(match hit {
                Hit::Title(_) => {
                    let entries: Vec<&Entry> = about.iter().filter(|e| downloads::group_key(&e.item) == *key).collect();
                    let series = g.kind == "series";
                    Card {
                        image: g.poster.clone(),
                        has_image: g.has_poster,
                        id: g.id.clone(),
                        // A show opens its page on its downloads.
                        kind: if series { "download-show" } else { "movie" }.into(),
                        title: g.title.clone(),
                        subtitle: title_subtitle(&entries).into(),
                        progress: if g.played { 0.0 } else { g.watched },
                        played: g.played,
                        unplayed_count: if series { g.unwatched } else { 0 },
                        ..Default::default()
                    }
                }
                Hit::Episode(i) => {
                    let r = downloads::row_of(&list[*i], false);
                    // Never a still of an episode: it could give one away.
                    if !posters.contains_key(key)
                        && let Some(img) = before.get(key).cloned().or_else(|| downloads::show_poster(&list[*i]))
                    {
                        posters.insert(key.clone(), img);
                    }
                    let poster = posters.get(key).cloned();
                    Card {
                        has_image: poster.is_some(),
                        image: poster.unwrap_or_default(),
                        id: r.id,
                        kind: "episode".into(),
                        title: r.title,
                        safe_title: g.title.clone(),
                        safe_subtitle: r.subtitle.clone(),
                        // The number first: a long show name would cut it off.
                        subtitle: join(&[r.subtitle.to_string(), g.title.to_string()]).into(),
                        progress: if r.played { 0.0 } else { r.watched },
                        played: r.played,
                        ..Default::default()
                    }
                }
            })
        })
        .collect();
    SHOW_POSTERS.set(posters);
    cards
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyfin::Item;

    fn movie(id: &str, name: &str) -> Entry {
        let item = Item { id: id.into(), name: name.into(), kind: ItemKind::Movie, ..Default::default() };
        let mut e = Entry::default();
        e.id = id.into();
        e.item = item;
        e
    }

    fn episode(id: &str, series: &str, name: &str) -> Entry {
        let mut e = movie(id, name);
        e.item.kind = ItemKind::Episode;
        e.item.series_id = Some(format!("id of {series}"));
        e.item.series_name = Some(series.into());
        e
    }

    #[test]
    fn second_lines() {
        let (one, two) = (episode("e1", "Lanterns", "Pilot"), episode("e2", "Lanterns", "The Ferry"));
        assert_eq!(title_subtitle(&[&one]), "Series · 1 episode");
        assert_eq!(title_subtitle(&[&one, &two]), "Series · 2 episodes");
        let mut film = movie("m", "Dusk");
        assert_eq!(title_subtitle(&[&film]), "Movie");
        film.item.production_year = Some(2023);
        assert_eq!(title_subtitle(&[&film]), "Movie · 2023");
    }
}
