//! The viewer's whole list entry for one anime, for editing it: status,
//! episodes, score, dates, rewatches and notes.
//!
//! Docs: "SaveMediaListEntry" and "DeleteMediaListEntry"
//! (<https://docs.anilist.co/reference/mutation>). Only what changed is
//! sent: AniList leaves an absent argument's field as it is, so an edit made
//! elsewhere meanwhile isn't undone.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Client, FuzzyDate, ListStatus, MediaListEntry, Title, score_100};
use crate::{Error, Result};

const ENTRY_FIELDS: &str = "id status progress repeat score(format: POINT_100) notes \
startedAt { year month day } completedAt { year month day }";

/// The editable part of a `MediaList` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u64,
    pub status: Option<ListStatus>,
    #[serde(default)]
    pub progress: Option<u32>,
    /// Times rewatched.
    #[serde(default)]
    pub repeat: Option<u32>,
    /// 1 to 100, `None` when not rated.
    #[serde(default, deserialize_with = "score_100")]
    pub score: Option<u32>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub started_at: Option<FuzzyDate>,
    #[serde(default)]
    pub completed_at: Option<FuzzyDate>,
}

impl Entry {
    /// The part of it that the rest of the crate goes by.
    pub fn summary(&self, media_id: u64) -> MediaListEntry {
        MediaListEntry {
            id: self.id,
            media_id,
            status: self.status,
            progress: self.progress,
            repeat: self.repeat,
            score: self.score,
            started_at: self.started_at,
            completed_at: self.completed_at,
            created_at: None,
        }
    }
}

/// An anime with the viewer's entry, if it is on their list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryMedia {
    pub id: u64,
    /// Total episodes; `None` while unknown.
    pub episodes: Option<u32>,
    /// `MediaFormat`.
    pub format: Option<String>,
    #[serde(default)]
    pub title: Title,
    #[serde(rename = "mediaListEntry", default)]
    pub entry: Option<Entry>,
}

/// What to change; `None` leaves a field as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryEdit {
    pub status: Option<ListStatus>,
    pub progress: Option<u32>,
    pub repeat: Option<u32>,
    /// 0 clears the score.
    pub score: Option<u8>,
    /// "" clears them.
    pub notes: Option<String>,
    /// `FuzzyDate::default()` clears the date.
    pub started_at: Option<FuzzyDate>,
    pub completed_at: Option<FuzzyDate>,
}

impl EntryEdit {
    pub fn is_empty(&self) -> bool {
        *self == EntryEdit::default()
    }
}

/// The mutation and its variables, with only the fields that change.
fn save_query(media_id: u64, entry_id: Option<u64>, e: &EntryEdit) -> (String, Value) {
    let mut vars = Map::new();
    let mut declared = Vec::new();
    let mut args = Vec::new();
    let mut add = |name: &str, ty: &str, value: Option<Value>| {
        if let Some(v) = value {
            declared.push(format!("${name}: {ty}"));
            args.push(format!("{name}: ${name}"));
            vars.insert(name.to_owned(), v);
        }
    };
    // An empty date is sent as nulls: that is how one is cleared.
    let date = |d: Option<FuzzyDate>| d.map(|d| json!({ "year": d.year, "month": d.month, "day": d.day }));
    add("id", "Int", entry_id.map(|v| json!(v)));
    add("mediaId", "Int", Some(json!(media_id)));
    add("status", "MediaListStatus", e.status.map(|v| json!(v)));
    add("progress", "Int", e.progress.map(|v| json!(v)));
    add("repeat", "Int", e.repeat.map(|v| json!(v)));
    add("scoreRaw", "Int", e.score.map(|v| json!(v)));
    add("notes", "String", e.notes.as_ref().map(|v| json!(v)));
    add("startedAt", "FuzzyDateInput", date(e.started_at));
    add("completedAt", "FuzzyDateInput", date(e.completed_at));
    let query = format!("mutation ({}) {{ SaveMediaListEntry({}) {{ {ENTRY_FIELDS} }} }}", declared.join(", "), args.join(", "));
    (query, Value::Object(vars))
}

impl Client {
    /// `media_id` with the viewer's whole entry.
    pub async fn entry(&self, media_id: u64) -> Result<EntryMedia> {
        if let Some(list) = self.own_mal() {
            return self.mal_entry(list, media_id).await;
        }
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "Media")]
            media: Option<EntryMedia>,
        }
        let query = format!(
            "query ($id: Int) {{ Media(id: $id, type: ANIME) {{ id episodes format \
title {{ romaji english native userPreferred }} mediaListEntry {{ {ENTRY_FIELDS} }} }} }}"
        );
        let d: Data = self.graphql(&query, json!({ "id": media_id })).await?;
        d.media.ok_or_else(|| Error::NotFound(format!("AniList media {media_id}")))
    }

    /// Changes the entry `entry_id` of `media_id`, or adds one (`None`).
    pub async fn save_entry(&self, media_id: u64, entry_id: Option<u64>, edit: &EntryEdit) -> Result<Entry> {
        if edit.score.is_some_and(|s| s > 100) {
            return Err(Error::InvalidInput("a score is 0 to 100".into()));
        }
        if let Some(list) = self.own_mal() {
            return self.mal_save_entry(list, media_id, edit).await;
        }
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "SaveMediaListEntry")]
            saved: Option<Entry>,
        }
        let (query, vars) = save_query(media_id, entry_id, edit);
        let r = self.graphql(&query, vars).await;
        let r = r.and_then(|d: Data| d.saved.ok_or_else(|| Error::Decode("SaveMediaListEntry returned null".into())));
        match &r {
            Ok(e) => self.entry_saved(&e.summary(media_id)),
            Err(e) => self.may_have_changed(e),
        }
        r
    }

    /// Takes an entry off the list, with its score, dates and notes. One
    /// already gone counts as done.
    pub async fn delete_entry(&self, entry_id: u64) -> Result<()> {
        if let Some(list) = self.own_mal() {
            return self.mal_delete(list, entry_id).await;
        }
        let r: Result<Value> = self
            .graphql("mutation ($id: Int) { DeleteMediaListEntry(id: $id) { deleted } }", json!({ "id": entry_id }))
            .await;
        match r {
            Ok(d) if d.pointer("/DeleteMediaListEntry/deleted") == Some(&json!(true)) => {}
            Ok(_) => return Err(Error::Decode("AniList didn't delete the entry".into())),
            Err(Error::NotFound(_)) => {}
            Err(e) => {
                self.may_have_changed(&e);
                return Err(e);
            }
        }
        self.entry_deleted(entry_id);
        Ok(())
    }
}
