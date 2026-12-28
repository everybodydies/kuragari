//! One title on the user's lists: how far it was watched, and changing its
//! list, episodes, rating, note and date.
//!
//! Each part has a request of its own on Simkl, so an edit sends only those
//! it needs. All of them name the title by Simkl's id alone.

use std::collections::HashMap;

use reqwest::Method;
use serde_json::{Map, Value, json};

use super::library::ListName;
use super::page::{list as items, number, text};
use super::search::Catalog;
use super::{Client, LookupKind, watched_body};
use crate::{Error, Ids, Result};

/// What Simkl saves for "a very long time ago": watched, nobody knows when.
pub const NO_DATE: &str = "1970-01-01T00:00:01Z";
/// Titles Simkl answers for in one question about episodes.
const WATCHED_MAX: usize = 100;
/// Characters Simkl keeps of a note.
pub const NOTE_LENGTH: usize = 140;

/// Episodes by season, as Simkl counts them (an anime has one season).
pub type Episodes = Vec<(u32, Vec<u32>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeState {
    pub season: u32,
    pub number: u32,
    pub watched: bool,
    pub aired: bool,
    /// ISO-8601; Simkl doesn't know it for every watched episode.
    pub watched_at: Option<String>,
}

/// Where a title stands, episode by episode.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// `None` when it is on no list.
    pub list: Option<ListName>,
    pub last_watched_at: Option<String>,
    /// In all, aired or not (0 for movies).
    pub total: u32,
    /// In order, without specials.
    pub episodes: Vec<EpisodeState>,
}

impl Progress {
    fn parse(v: &Value) -> Progress {
        let mut episodes: Vec<EpisodeState> = items(v, "seasons")
            .filter_map(|s| Some((number(s, "number")?, s)))
            .flat_map(|(season, s)| {
                items(s, "episodes").filter_map(move |e| {
                    let is = |key: &str| e.get(key).and_then(Value::as_bool).unwrap_or(false);
                    Some(EpisodeState {
                        season,
                        number: number(e, "number")?,
                        watched: is("watched"),
                        aired: is("aired"),
                        watched_at: text(e, "last_watched_at"),
                    })
                })
            })
            .collect();
        episodes.sort_by_key(|e| (e.season, e.number));
        Progress {
            list: text(v, "list").and_then(|l| ListName::parse(&l)),
            last_watched_at: text(v, "last_watched_at"),
            total: number(v, "episodes_total").unwrap_or(0),
            episodes,
        }
    }
}

/// A date a title was finished on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// ISO-8601, or [`NO_DATE`].
    pub at: String,
    /// Which episodes get it. Simkl has no date for a whole show; a movie
    /// has none of these.
    pub episodes: Episodes,
}

/// What to change of an entry; what is empty stays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryEdit {
    pub watch: Episodes,
    /// When those were watched; now, without it.
    pub watched_at: Option<String>,
    pub unwatch: Episodes,
    pub list: Option<ListName>,
    /// 1 to 10; 0 takes it off.
    pub rating: Option<u8>,
    /// "" takes it off. Who can see a note stays as it is; a new one is
    /// private.
    pub note: Option<String>,
    pub new_note: bool,
    pub finished: Option<Finished>,
}

impl EntryEdit {
    pub fn is_empty(&self) -> bool {
        *self == EntryEdit { watched_at: self.watched_at.clone(), new_note: self.new_note, ..EntryEdit::default() }
    }
}

/// The list's name in a request.
fn to(list: ListName) -> &'static str {
    match list {
        ListName::Watching => "watching",
        ListName::PlanToWatch => "plantowatch",
        ListName::Completed => "completed",
        ListName::Hold => "hold",
        ListName::Dropped => "dropped",
    }
}

/// `{ "shows": [{ "ids": { "simkl" }, ... }] }`. Anime can be sent as a show.
fn body(catalog: Catalog, id: u64, fields: Value) -> Value {
    let mut item = Map::new();
    item.insert("ids".into(), json!({ "simkl": id }));
    if let Value::Object(fields) = fields {
        item.extend(fields);
    }
    let key = if catalog == Catalog::Movie { "movies" } else { "shows" };
    json!({ key: [item] })
}

fn seasons(episodes: &Episodes, watched_at: Option<&str>) -> Value {
    let one = |n: &u32| match watched_at {
        Some(at) => json!({ "number": n, "watched_at": at }),
        None => json!({ "number": n }),
    };
    episodes.iter().map(|(season, e)| json!({ "number": season, "episodes": e.iter().map(one).collect::<Value>() })).collect()
}

/// Simkl answers 201 for what it didn't do too, and says so inside.
fn refused(answer: &Value) -> Result<()> {
    if let Some(e) = items(answer, "errors").next() {
        let code = text(e, "error").or_else(|| text(e, "code")).unwrap_or_else(|| "refused".into());
        return Err(Error::InvalidInput(code));
    }
    let left = answer.get("not_found").and_then(Value::as_object);
    match left.into_iter().flatten().find(|(_, v)| v.as_array().is_some_and(|a| !a.is_empty())) {
        Some((kind, _)) => Err(Error::NotFound(format!("Simkl didn't find the {kind}"))),
        None => Ok(()),
    }
}

/// Taking off what isn't there is done, too.
fn gone(answer: Result<Value>) -> Result<()> {
    match answer {
        Err(Error::NotFound(_)) => Ok(()),
        r => r.map(|_| ()),
    }
}

impl Client {
    /// How far the user watched the title with this Simkl id.
    ///
    /// Docs: "Look up watched status for items", `POST /sync/watched` with
    /// `extended=episodes`
    /// (<https://api.simkl.org/api-reference/simkl/get-watched>).
    pub async fn progress(&self, catalog: Catalog, id: u64) -> Result<Progress> {
        let kind = if catalog == Catalog::Movie { LookupKind::Movie } else { LookupKind::Show };
        let body = watched_body(kind, &Ids { simkl: Some(id), ..Ids::default() })?;
        let resp = self
            .send(Method::POST, "/sync/watched", |r| {
                let r = r.json(&body);
                if kind == LookupKind::Show { r.query(&[("extended", "episodes")]) } else { r }
            })
            .await?;
        let answer: Value = resp.json().await?;
        match answer.get(0) {
            Some(v) if v.get("result").and_then(Value::as_str) != Some("not_found") => Ok(Progress::parse(v)),
            _ => Err(Error::NotFound("Simkl doesn't have this title".into())),
        }
    }

    /// [`Client::progress`] of several shows and anime, by Simkl id. Those Simkl
    /// doesn't have are left out.
    pub async fn progress_of(&self, ids: &[u64]) -> Result<HashMap<u64, Progress>> {
        let mut out = HashMap::new();
        for ids in ids.chunks(WATCHED_MAX) {
            let body: Value = ids.iter().map(|id| json!({ "ids": { "simkl": id }, "type": "show" })).collect();
            let resp = self.send(Method::POST, "/sync/watched", |r| r.json(&body).query(&[("extended", "episodes")])).await?;
            let answer: Value = resp.json().await?;
            // In the order they were asked in.
            for (id, v) in ids.iter().zip(answer.as_array().into_iter().flatten()) {
                if v.get("result").and_then(Value::as_str) != Some("not_found") {
                    out.insert(*id, Progress::parse(v));
                }
            }
        }
        Ok(out)
    }

    async fn change(&self, path: &str, body: &Value) -> Result<Value> {
        let answer: Value = self.send(Method::POST, path, |r| r.json(body)).await?.json().await?;
        refused(&answer)?;
        Ok(answer)
    }

    /// Sends `edit`, and returns the list Simkl put the title on when that
    /// was asked for: a show that isn't over yet can't be completed. Each part
    /// is taken out of `edit` once it is in, and the first that fails stops
    /// it, so what is left then wasn't saved.
    ///
    /// Docs: `POST /sync/history`, `/sync/history/remove`,
    /// `/sync/add-to-list`, `/sync/ratings`, `/sync/ratings/remove`,
    /// `/sync/history/edit-memos` and `/sync/history/edit-dates`
    /// (<https://api.simkl.org/api-reference/simkl/add-to-list> and beside it).
    pub async fn save_entry(&self, catalog: Catalog, id: u64, edit: &mut EntryEdit) -> Result<Option<ListName>> {
        let on = |fields| body(catalog, id, fields);
        let at = edit.watched_at.clone();
        let at = at.as_deref();
        if !edit.unwatch.is_empty() {
            self.change("/sync/history/remove", &on(json!({ "seasons": seasons(&edit.unwatch, None) }))).await?;
            edit.unwatch.clear();
        }
        if !edit.watch.is_empty() {
            self.change("/sync/history", &on(json!({ "seasons": seasons(&edit.watch, at) }))).await?;
            edit.watch.clear();
        }
        let mut list = None;
        // After the episodes, which can move a title to another list.
        if let Some(l) = edit.list {
            let mut fields = json!({ "to": to(l) });
            if let Some(at) = at.filter(|_| catalog == Catalog::Movie && l == ListName::Completed) {
                fields["watched_at"] = json!(at);
            }
            let answer = self.change("/sync/add-to-list", &on(fields)).await?;
            let added = answer.get("added").and_then(Value::as_object);
            let now = added.into_iter().flatten().filter_map(|(_, v)| v.get(0)).find_map(|v| text(v, "to"));
            list = now.and_then(|l| ListName::parse(&l)).or(Some(l));
            edit.list = None;
        }
        match edit.rating {
            Some(0) => {
                gone(self.change("/sync/ratings/remove", &on(json!({}))).await)?;
            }
            Some(r) if r <= 10 => {
                self.change("/sync/ratings", &on(json!({ "rating": r }))).await?;
            }
            Some(r) => return Err(Error::InvalidInput(format!("rating {r} is outside 1 to 10"))),
            None => {}
        }
        edit.rating = None;
        if let Some(note) = &edit.note {
            let memo = if edit.new_note { json!({ "text": note, "is_private": true }) } else { json!(note) };
            let sent = self.change("/sync/history/edit-memos", &on(json!({ "memo": memo }))).await;
            if note.is_empty() { gone(sent)? } else { sent.map(|_| ())? }
            edit.note = None;
        }
        if let Some(f) = &edit.finished {
            let fields = if catalog == Catalog::Movie { json!({ "watched_at": f.at }) } else { json!({ "seasons": seasons(&f.episodes, Some(&f.at)) }) };
            self.change("/sync/history/edit-dates", &on(fields)).await?;
            edit.finished = None;
        }
        Ok(list)
    }

    /// Takes a title off the user's lists, with its history, rating and note.
    ///
    /// Docs: "Remove from history", `POST /sync/history/remove` without
    /// seasons (<https://api.simkl.org/api-reference/simkl/remove-from-history>).
    pub async fn remove_entry(&self, catalog: Catalog, id: u64) -> Result<()> {
        self.change("/sync/history/remove", &body(catalog, id, json!({}))).await.map(|_| ())
    }
}

/// The note of a row of the lists (`memos=yes`): `{ "text", "is_private" }`,
/// or `{}` without one.
pub(super) fn note_of(row: &Value) -> Option<String> {
    text(row.get("memo")?, "text")
}
