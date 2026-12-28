//! Where AniList's answers are kept between starts: the store's cache, up to
//! a size.

use std::sync::atomic::{AtomicU32, Ordering};

use trackers::anilist::Shelf;

/// All of them together. A page is about 30 KB.
const MOST: u64 = 25 * 1024 * 1024;
/// What their keys start with, with a sign-in and without.
const PREFIX: &str = "anilist";
/// The size is looked at once in this many answers.
const EVERY: u32 = 20;

pub(super) struct StoreShelf {
    store: store::Store,
    put: AtomicU32,
}

impl StoreShelf {
    pub fn new(store: store::Store) -> Self {
        StoreShelf { store, put: AtomicU32::new(0) }
    }
}

fn logged<T>(r: store::Result<T>) -> Option<T> {
    r.map_err(|e| log::warn!("the kept AniList answers: {e}")).ok()
}

impl Shelf for StoreShelf {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        Some(logged(self.store.cache_get_with_age(key))??.0)
    }

    fn put(&self, key: &str, bytes: &[u8]) {
        logged(self.store.cache_put(key, bytes));
        // The oldest go first.
        if self.put.fetch_add(1, Ordering::Relaxed).is_multiple_of(EVERY) {
            logged(self.store.cache_prune(PREFIX, MOST));
        }
    }

    fn remove(&self, key: &str) {
        logged(self.store.cache_delete(key));
    }

    fn clear(&self, prefix: &str, but: Option<&str>) {
        logged(match but {
            Some(but) => self.store.cache_clear_but(prefix, but),
            None => self.store.cache_clear(prefix),
        });
    }
}
