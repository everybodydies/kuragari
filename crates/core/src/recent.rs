//! The last few searches someone went on with, newest first. Every Jellyfin
//! user has their own.

use store::Store;

/// Where they were kept while everyone shared them.
const SHARED: &str = "search.recent";
const MOST: usize = 5;

/// The searches of `account` (server id, user id), after `change`. Signed out
/// there are none.
pub fn update(store: &Store, account: Option<&(String, String)>, change: impl FnOnce(&mut Vec<String>)) -> Vec<String> {
    let Some((server, user)) = account else { return Vec::new() };
    let key = format!("{SHARED}.{server}.{user}");
    let own: Option<Vec<String>> = store.get(&key).ok().flatten();
    // The shared ones go to whoever is the first to sign in since.
    let shared: Option<Vec<String>> = store.get(SHARED).ok().flatten();
    let before = own.clone().or_else(|| shared.clone()).unwrap_or_default();
    let mut list = before.clone();
    change(&mut list);
    let saved = if own.is_none() || list != before { store.set(&key, &list) } else { Ok(()) };
    match saved {
        Ok(()) if shared.is_some() => {
            if let Err(e) = store.delete(SHARED) {
                log::warn!("can't take away the shared recent searches: {e}");
            }
        }
        Ok(()) => {}
        Err(e) => log::warn!("can't save recent searches: {e}"),
    }
    list
}

/// Puts `text` first, unless it is too short to look for.
pub fn remember(list: &mut Vec<String>, text: &str) {
    let text = text.trim();
    if text.chars().count() < 2 {
        return;
    }
    list.retain(|q| q.to_lowercase() != text.to_lowercase());
    list.insert(0, text.to_string());
    list.truncate(MOST);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_comes_first_and_once() {
        let mut list = Vec::new();
        for text in ["Dune", " ", "x", "Écran", " dune ", "écran", "a1", "b2", "c3", "d4"] {
            remember(&mut list, text);
        }
        assert_eq!(list, ["d4", "c3", "b2", "a1", "écran"]);
    }

    #[test]
    fn everyone_has_their_own() {
        let store = Store::open_in_memory().expect("store");
        store.set(SHARED, &["old"]).expect("set");
        let (ann, ben) = (("s".to_string(), "ann".to_string()), ("s".to_string(), "ben".to_string()));
        let read = |who: &(String, String)| update(&store, Some(who), |_| {});
        assert_eq!(update(&store, None, |_| {}), Vec::<String>::new());
        assert_eq!(read(&ann), ["old"], "from before, to the first one");
        assert_eq!(update(&store, Some(&ann), |l| remember(l, "dune")), ["dune", "old"]);
        assert!(read(&ben).is_empty());
        update(&store, Some(&ben), |l| remember(l, "heat"));
        assert_eq!((read(&ann), read(&ben)), (vec!["dune".into(), "old".into()], vec!["heat".to_string()]));
        assert!(update(&store, Some(&ann), Vec::clear).is_empty() && read(&ann).is_empty());
    }
}
