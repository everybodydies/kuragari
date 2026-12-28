//! The user's whole Simkl library: every movie, show and anime on one of
//! their lists, kept up to date with the smallest questions Simkl offers.
//!
//! Docs: "Sync guide" (<https://api.simkl.org/guides/sync>). The first time
//! each catalog is read in full; after that `/sync/activities` says what
//! moved, and only that is asked for (`date_from`). What was read is a
//! [`LibrarySnapshot`], for the caller to save: the docs want it to outlive
//! the app, because reading everything again and again is what they forbid.

use std::collections::HashSet;
use std::time::Duration;

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::page::{ids_of, list, name, number, poster_url, simkl_id, text};
use super::{Catalog, Client};
use crate::{Ids, Result};

/// The user's list a title is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListName {
    /// Shows and anime only, as [`ListName::Hold`].
    Watching,
    PlanToWatch,
    Completed,
    Hold,
    Dropped,
}

impl ListName {
    pub(super) fn parse(s: &str) -> Option<ListName> {
        Some(match s {
            "watching" => ListName::Watching,
            "plantowatch" => ListName::PlanToWatch,
            "completed" => ListName::Completed,
            "hold" => ListName::Hold,
            // Client ids up to 45340 still get the older name.
            "dropped" | "notinteresting" => ListName::Dropped,
            _ => return None,
        })
    }
}

/// One title on the user's lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListItem {
    pub id: u64,
    pub catalog: Catalog,
    pub list: ListName,
    pub title: String,
    pub year: Option<u32>,
    /// Anime only: `tv`, `movie`, `ova`, `ona`, `special`, ...
    pub anime_type: Option<String>,
    pub ids: Ids,
    /// Image path fragment, see [`ListItem::poster_url`].
    pub poster: Option<String>,
    /// The user's rating, 1 to 10.
    pub rating: Option<u8>,
    /// Episodes seen, in all, and still to air (0 for movies).
    pub watched: u32,
    pub total: u32,
    pub not_aired: u32,
    /// ISO-8601 times, as Simkl writes them.
    pub added_at: Option<String>,
    pub last_watched_at: Option<String>,
    pub rated_at: Option<String>,
    /// The user's note.
    #[serde(default)]
    pub note: Option<String>,
}

impl ListItem {
    pub fn poster_url(&self) -> Option<String> {
        poster_url(self.poster.as_deref())
    }

    /// `None` for a row without a title, an id or a list Kuragari knows.
    fn parse(catalog: Catalog, row: &Value) -> Option<ListItem> {
        let media = media_of(row)?;
        let ids = media.get("ids")?;
        let count = |key| number(row, key).unwrap_or(0);
        Some(ListItem {
            id: simkl_id(ids)?,
            catalog,
            list: ListName::parse(&text(row, "status")?)?,
            title: name(media)?,
            year: number(media, "year"),
            anime_type: text(row, "anime_type"),
            ids: ids_of(ids),
            poster: text(media, "poster"),
            rating: rating_of(row),
            watched: count("watched_episodes_count"),
            total: count("total_episodes_count"),
            not_aired: count("not_aired_episodes_count"),
            added_at: text(row, "added_to_watchlist_at"),
            last_watched_at: text(row, "last_watched_at"),
            rated_at: text(row, "user_rated_at"),
            note: super::entry::note_of(row),
        })
    }
}

/// The title itself: `movie` in the movies' rows, `show` in the others'.
fn media_of(row: &Value) -> Option<&Value> {
    row.get("show").or_else(|| row.get("movie"))
}

fn rating_of(row: &Value) -> Option<u8> {
    number(row, "user_rating").and_then(|r| u8::try_from(r).ok()).filter(|r| *r <= 10)
}

/// Simkl's three lists: the catalog, its part of an address and its name in
/// the activities.
const CATALOGS: [(Catalog, &str, &str); 3] =
    [(Catalog::Tv, "shows", "tv_shows"), (Catalog::Movie, "movies", "movies"), (Catalog::Anime, "anime", "anime")];

/// The activities that move titles between lists, or their episodes.
const LIST_STAMPS: [&str; 6] = ["watching", "plantowatch", "completed", "hold", "dropped", "notinteresting"];

/// How long one list may take to arrive: thousands of titles are a lot more
/// than any other answer.
const READ_TIMEOUT: Duration = Duration::from_secs(180);

/// The library as it was last read, with Simkl's activities just before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibrarySnapshot {
    activities: Value,
    pub items: Vec<ListItem>,
}

impl LibrarySnapshot {
    /// Puts a note that was just saved in, as Simkl has it. Its docs don't
    /// say that a changed note shows in the activities.
    pub fn set_note(&mut self, catalog: Catalog, id: u64, note: Option<String>) {
        if let Some(i) = self.items.iter_mut().find(|i| (i.catalog, i.id) == (catalog, id)) {
            i.note = note;
        }
    }

    /// When anything last changed, which later questions start from.
    fn since(&self) -> Option<&str> {
        self.activities.get("all").and_then(Value::as_str).filter(|s| !s.is_empty())
    }

    /// Whether one of `stamps` of `catalog` differs in `now`.
    fn moved(&self, now: &Value, catalog: &str, stamps: &[&str]) -> bool {
        let at = |v: &Value, stamp: &str| v.get(catalog).and_then(|c| c.get(stamp)).and_then(Value::as_str).map(str::to_owned);
        stamps.iter().any(|s| at(&self.activities, s) != at(now, s))
    }

    /// Puts `changed` in the place of what was known of those titles.
    fn merge(&mut self, changed: Vec<ListItem>) {
        for item in changed {
            match self.items.iter_mut().find(|i| (i.catalog, i.id) == (item.catalog, item.id)) {
                Some(old) => *old = item,
                None => self.items.push(item),
            }
        }
    }
}

impl Client {
    /// The user's library: `saved` brought up to date, or all of it without
    /// one. An error leaves `saved` what it was, to be tried again.
    pub async fn library(&self, saved: Option<LibrarySnapshot>) -> Result<LibrarySnapshot> {
        // Asked first, so a change made meanwhile is caught next time.
        let now = self.activities().await?;
        let Some((mut library, since)) = saved.and_then(|s| {
            let since = s.since()?.to_owned();
            Some((s, since))
        }) else {
            let mut items = Vec::new();
            // One after another, as the docs ask.
            for (catalog, path, _) in CATALOGS {
                items.extend(self.list_items(catalog, path, None).await?);
            }
            return Ok(LibrarySnapshot { activities: now, items });
        };
        if now.get("all").and_then(Value::as_str) == Some(since.as_str()) {
            return Ok(library);
        }
        for (catalog, path, key) in CATALOGS {
            if library.moved(&now, key, &LIST_STAMPS) {
                library.merge(self.list_items(catalog, path, Some(&since)).await?);
            }
            // Neither of these shows in what changed on the lists.
            if library.moved(&now, key, &["rated_at"]) {
                self.update_ratings(&mut library, catalog, path, &since).await?;
            }
            if library.moved(&now, key, &["removed_from_list"]) {
                let left = self.listed_ids(path).await?;
                library.items.retain(|i| i.catalog != catalog || left.contains(&i.id));
            }
        }
        library.activities = now;
        Ok(library)
    }

    /// Docs: "Get all items", `GET /sync/all-items/{type}`
    /// (<https://api.simkl.org/api-reference/simkl/get-all-items>).
    async fn all_items(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let path = format!("/sync/all-items/{path}");
        let resp = self.send(Method::GET, &path, |r| r.query(query).timeout(READ_TIMEOUT)).await?;
        // Nothing to say is `{}`, or `null`.
        Ok(resp.json().await?)
    }

    async fn list_items(&self, catalog: Catalog, path: &str, since: Option<&str>) -> Result<Vec<ListItem>> {
        let mut query = vec![("language", "en"), ("memos", "yes")];
        query.extend(since.map(|s| ("date_from", s)));
        let body = self.all_items(path, &query).await?;
        Ok(list(&body, path).filter_map(|row| ListItem::parse(catalog, row)).collect())
    }

    /// What is still on the user's lists of one catalog.
    async fn listed_ids(&self, path: &str) -> Result<HashSet<u64>> {
        let body = self.all_items(path, &[("extended", "simkl_ids_only")]).await?;
        Ok(list(&body, path).filter_map(|row| simkl_id(media_of(row)?.get("ids")?)).collect())
    }

    /// Docs: "Get the user's rated items", `GET /sync/ratings/{type}` with
    /// `date_from` and no rating, which names removed ratings too (`null`).
    async fn update_ratings(&self, library: &mut LibrarySnapshot, catalog: Catalog, path: &str, since: &str) -> Result<()> {
        let at = format!("/sync/ratings/{path}");
        let resp = self.send(Method::GET, &at, |r| r.query(&[("date_from", since)])).await?;
        let body: Value = resp.json().await?;
        for row in list(&body, path) {
            let Some(id) = media_of(row).and_then(|m| simkl_id(m.get("ids")?)) else { continue };
            if let Some(item) = library.items.iter_mut().find(|i| (i.catalog, i.id) == (catalog, id)) {
                item.rating = rating_of(row);
                item.rated_at = text(row, "user_rated_at");
            }
        }
        Ok(())
    }
}
