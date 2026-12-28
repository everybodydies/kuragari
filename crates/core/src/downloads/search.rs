//! Search without the server: which downloads match what was typed.

use jellyfin::ItemKind;

use super::{Entry, group_key};
use crate::title_search::{Match, best, fold, rank};

/// As many as a search on the server returns.
const LIMIT: usize = 40;

/// One match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// A show or a movie, by the key it is filed under in Downloads.
    Title(String),
    /// An episode, by its place in the list.
    Episode(usize),
}

/// What in `list` matches: shows and movies first, then episodes by their
/// own name, as on the server. `original` gives a series' original title.
pub fn find(list: &[Entry], query: &str, movies: bool, shows: bool, original: impl Fn(&str) -> Option<String>) -> Vec<Hit> {
    let query = fold(query);
    let mut hits: Vec<(bool, Match, String, Hit)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (i, e) in list.iter().enumerate() {
        let episode = e.item.kind == ItemKind::Episode;
        if !(if episode { shows } else { movies }) {
            continue;
        }
        let key = group_key(&e.item);
        if episode && let Some(r) = rank(&e.item.name, &query) {
            hits.push((true, r, fold(&e.item.name), Hit::Episode(i)));
        }
        if seen.contains(&key) {
            continue;
        }
        let (name, original) = if episode {
            (e.item.series_name.clone().unwrap_or_default(), original(&key))
        } else {
            (e.item.name.clone(), e.item.original_title.clone())
        };
        if let Some(r) = best([Some(name.as_str()), original.as_deref()].into_iter().flatten(), &query) {
            hits.push((false, r, fold(&name), Hit::Title(key.clone())));
        }
        seen.push(key);
    }
    // Stable: episodes of one name keep the list's order.
    hits.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    hits.truncate(LIMIT);
    hits.into_iter().map(|(_, _, _, hit)| hit).collect()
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

    fn title(key: &str) -> Hit {
        Hit::Title(key.into())
    }

    fn found(list: &[Entry], query: &str) -> Vec<Hit> {
        find(list, query, true, true, |_| None)
    }

    #[test]
    fn every_word_has_to_match() {
        let list = [movie("1", "The Long Dusk"), movie("2", "Dusk"), movie("3", "葬送のフリーレン")];
        assert_eq!(found(&list, "dusk long"), [title("1")]);
        assert_eq!(found(&list, "long night"), []);
        assert_eq!(found(&list, "フリーレン"), [title("3")]);
        // Nothing to look for isn't everything.
        assert_eq!(found(&list, " ?! "), []);
    }

    #[test]
    fn best_matches_come_first_and_episodes_last() {
        let list = [
            episode("e1", "Lanterns", "Sunrise"),
            movie("in", "Midsunday"),
            movie("word", "Black Sunday"),
            movie("start", "Sunday"),
        ];
        assert_eq!(found(&list, "sun"), [title("start"), title("word"), title("in"), Hit::Episode(0)]);
    }

    #[test]
    fn a_show_is_one_result_and_its_episodes_match_by_their_own_name() {
        let list = [episode("e1", "Lanterns", "Pilot"), episode("e2", "Lanterns", "The Ferry")];
        assert_eq!(found(&list, "lantern"), [title("id of Lanterns")]);
        assert_eq!(found(&list, "ferry"), [Hit::Episode(1)]);
    }

    #[test]
    fn original_titles_match() {
        let mut film = movie("m", "Spirited Away");
        film.item.original_title = Some("Sen to Chihiro no Kamikakushi".into());
        let list = [film, episode("e1", "Frieren", "Pilot")];
        assert_eq!(found(&list, "chihiro"), [title("m")]);
        let original = |key: &str| (key == "id of Frieren").then(|| "Sousou no Frieren".to_string());
        assert_eq!(find(&list, "sousou", true, true, original), [title("id of Frieren")]);
    }

    #[test]
    fn the_type_filter_holds() {
        let list = [movie("m", "Dusk"), episode("e1", "Dusk Patrol", "Dusk")];
        assert_eq!(find(&list, "dusk", true, false, |_| None), [title("m")]);
        assert_eq!(find(&list, "dusk", false, true, |_| None), [title("id of Dusk Patrol"), Hit::Episode(1)]);
    }

    #[test]
    fn at_most_as_many_as_the_server_gives() {
        let list: Vec<Entry> = (0..60).map(|i| movie(&i.to_string(), &format!("Dusk {i}"))).collect();
        assert_eq!(found(&list, "dusk").len(), LIMIT);
    }
}
