//! The series of downloaded episodes, kept so that their pages say the same
//! without the server: an episode only knows its show's name.

use std::collections::HashMap;

use jellyfin::{Client, Item, ItemKind};

use super::{Account, Downloads};
use crate::details::count_seasons;

/// Settings key of the series, by their ids. Only a copy of what the server
/// has: what is lost or unreadable is fetched again.
pub const SERIES_KEY: &str = "downloads.shows";

/// The saved series, without those that can't be read.
pub fn parse_series(raw: HashMap<String, serde_json::Value>) -> HashMap<String, Item> {
    raw.into_iter().filter_map(|(id, v)| Some((id, serde_json::from_value(v).ok()?))).collect()
}

/// A series as it is kept.
pub async fn read_series(client: &Client, id: &str) -> jellyfin::Result<Item> {
    let mut item = client.item(id).await?;
    // Watched state lives on the downloads themselves.
    item.user_data = None;
    if item.kind == ItemKind::Series {
        match client.seasons(id).await {
            Ok(seasons) => count_seasons(&mut item, &seasons),
            Err(e) => log::debug!("seasons of {id}: {e}"),
        }
    }
    Ok(item)
}

/// Those of `wanted` ([`Downloads::series_ids`]) that aren't kept yet and that
/// this account's server knows.
pub fn missing_series(wanted: &HashMap<String, bool>, kept: &HashMap<String, Item>) -> Vec<String> {
    wanted.iter().filter(|(id, mine)| **mine && !kept.contains_key(*id)).map(|(id, _)| id.clone()).collect()
}

impl Downloads {
    /// The series of all episodes on the list or waiting for Undo, and whether
    /// `account` downloaded any of them. `None` when the list isn't complete.
    pub fn series_ids(&self, account: Option<&Account>) -> Option<HashMap<String, bool>> {
        if !self.all_readable() {
            return None;
        }
        // The list and the trash are read together, as when they are saved.
        self.with_entries(|es| {
            self.with_trash(|trash| {
                let waiting = trash.iter().flat_map(|b| b.entries.iter().map(|t| &t.entry));
                let mut ids: HashMap<String, bool> = HashMap::new();
                for e in es.iter().filter(|e| !e.removed).chain(waiting).filter(|e| e.item.kind == ItemKind::Episode) {
                    if let Some(id) = &e.item.series_id {
                        *ids.entry(id.clone()).or_default() |= account.is_some_and(|a| e.belongs_to(a));
                    }
                }
                ids
            })
        })
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_shows() {
        // "c" is from another account's server.
        let wanted: HashMap<String, bool> = [("a".into(), true), ("b".into(), true), ("c".into(), false)].into();
        let shows: HashMap<String, Item> = [("a".to_string(), Item::default())].into();
        assert_eq!(missing_series(&wanted, &shows), ["b"]);
    }

    #[test]
    fn a_kept_series_reads_back_the_same_and_a_broken_one_is_dropped() {
        let item = Item {
            id: "s1".into(),
            name: "Meridian".into(),
            kind: ItemKind::Series,
            overview: Some("Two sisters chart a coast that moves.".into()),
            community_rating: Some(8.4),
            provider_ids: [("Tvdb".to_string(), "77".to_string())].into(),
            ..Default::default()
        };
        let raw = [("s1".to_string(), serde_json::to_value(&item).unwrap()), ("s2".to_string(), serde_json::json!(3))];
        assert_eq!(parse_series(raw.into()), [("s1".to_string(), item)].into());
    }
}
