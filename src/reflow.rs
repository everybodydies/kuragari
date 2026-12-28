//! Updates a row of cards in place (Home's reload), so the UI can animate
//! the change instead of rebuilding the row: cards that stay keep their
//! instance and slide to their new place, a card that goes first fades out
//! (status "leaving"), and a card that comes in fades in where it lands
//! (status "arriving"). Shared with ui-preview (included by path), so it
//! only knows cards through the `Keyed` trait.

use slint::{Model, VecModel};

/// What reflow needs from a card.
pub trait Keyed: Clone + 'static {
    fn key(&self) -> &str;
    fn status(&self) -> &str;
    fn set_status(&mut self, status: &str);
    /// Takes what the old copy of the same item had that the new one
    /// lacks (artwork already loaded).
    fn adopt(&mut self, old: &Self);
}

/// Indexes of `old` that stay in place: the longest run of items that
/// keep their order in `new` (a longest common subsequence by key).
pub fn kept<T: Keyed>(old: &[T], new: &[T]) -> Vec<bool> {
    let (n, m) = (old.len(), new.len());
    let mut len = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            len[i][j] = if old[i].key() == new[j].key() {
                len[i + 1][j + 1] + 1
            } else {
                len[i + 1][j].max(len[i][j + 1])
            };
        }
    }
    let mut keep = vec![false; n];
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old[i].key() == new[j].key() {
            keep[i] = true;
            i += 1;
            j += 1;
        } else if len[i + 1][j] >= len[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    keep
}

/// First step: marks the cards that won't stay where they are as leaving
/// (they fade out). Returns whether any were marked; if so, call `settle`
/// once they have faded, otherwise call it right away.
pub fn leave<T: Keyed>(model: &VecModel<T>, new: &[T]) -> bool {
    // A card still leaving from an earlier reload goes now.
    for i in (0..model.row_count()).rev() {
        if model.row_data(i).is_some_and(|c| c.status() == "leaving") {
            model.remove(i);
        }
    }
    let old: Vec<T> = model.iter().collect();
    let mut any = false;
    for (i, keep) in kept(&old, new).into_iter().enumerate() {
        if !keep {
            let mut c = old[i].clone();
            c.set_status("leaving");
            model.set_row_data(i, c);
            any = true;
        }
    }
    any
}

/// Second step: takes the leaving cards away and puts `new` in place. The
/// cards that stayed are updated where they are (so they slide when their
/// index changes); the rest are inserted as arriving, keeping artwork the
/// row already had for them (a card that moved).
pub fn settle<T: Keyed>(model: &VecModel<T>, new: Vec<T>) {
    let before: Vec<T> = model.iter().collect();
    for i in (0..model.row_count()).rev() {
        if model.row_data(i).is_some_and(|c| c.status() == "leaving") {
            model.remove(i);
        }
    }
    let mut k = 0;
    for mut card in new {
        if let Some(old) = before.iter().find(|o| o.key() == card.key()) {
            card.adopt(old);
        }
        let same = model.row_data(k).is_some_and(|c| c.key() == card.key());
        if same {
            model.set_row_data(k, card);
        } else {
            if card.status().is_empty() {
                card.set_status("arriving");
            }
            model.insert(k, card);
        }
        k += 1;
    }
    while model.row_count() > k {
        model.remove(model.row_count() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct C(String, String, bool);
    impl Keyed for C {
        fn key(&self) -> &str {
            &self.0
        }
        fn status(&self) -> &str {
            &self.1
        }
        fn set_status(&mut self, s: &str) {
            self.1 = s.into();
        }
        fn adopt(&mut self, old: &Self) {
            self.2 |= old.2;
        }
    }
    fn cards(keys: &str) -> Vec<C> {
        keys.chars().map(|k| C(k.to_string(), String::new(), false)).collect()
    }
    fn keys(m: &VecModel<C>) -> String {
        m.iter().map(|c| c.0).collect()
    }

    #[test]
    fn moved_card_leaves_and_arrives() {
        let m = VecModel::from(cards("abcd"));
        m.set_row_data(2, C("c".into(), String::new(), true));
        let new = cards("cabd");
        assert!(leave(&m, &new));
        assert_eq!(m.row_data(2).unwrap().1, "leaving");
        assert_eq!(m.row_data(0).unwrap().1, "");
        settle(&m, new);
        assert_eq!(keys(&m), "cabd");
        let c = m.row_data(0).unwrap();
        assert_eq!(c.1, "arriving");
        assert!(c.2, "keeps its artwork");
        assert_eq!(m.row_data(1).unwrap().1, "");
    }

    #[test]
    fn same_order_changes_nothing_structural() {
        let m = VecModel::from(cards("abc"));
        assert!(!leave(&m, &cards("abc")));
        settle(&m, cards("abc"));
        assert_eq!(keys(&m), "abc");
        assert!(m.iter().all(|c| c.1.is_empty()));
    }

    #[test]
    fn removals_and_additions() {
        let m = VecModel::from(cards("abcde"));
        let new = cards("xbdy");
        assert!(leave(&m, &new));
        settle(&m, new);
        assert_eq!(keys(&m), "xbdy");
        let st: Vec<String> = m.iter().map(|c| c.1).collect();
        assert_eq!(st, ["arriving", "", "", "arriving"]);
    }

    #[test]
    fn empty_old() {
        let m = VecModel::from(Vec::<C>::new());
        assert!(!leave(&m, &cards("ab")));
        settle(&m, cards("ab"));
        assert_eq!(keys(&m), "ab");
    }
}
