//! Watching something again, which Simkl keeps apart from the first time.
//!
//! Docs: "Rewatches" (<https://api.simkl.org/guides/rewatches>). Only PRO and
//! VIP accounts have them: for others Simkl takes the update and does nothing.

use super::*;

/// What came of [`Client::mark_rewatched`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rewatched {
    /// Saved to a rewatch. Its id is for the updates that follow, unless they
    /// may be for another title: an anime's seasons are titles of their own,
    /// which the ids of its series don't tell.
    Saved(Option<u64>),
    /// It wasn't on the user's history yet, and is now.
    FirstWatch,
    /// The account has no rewatches (any more).
    NeedsPro,
    /// It is only planned: mark it watched first.
    Planned,
    /// It was seen less than two days before.
    TooSoon,
    /// Nothing changed, without a reason: also what a free account gets.
    Ignored,
    /// Simkl couldn't match the ids.
    NotFound,
}

#[derive(Debug, Deserialize)]
struct Answer {
    #[serde(default)]
    added: Option<AnswerAdded>,
    #[serde(default)]
    not_found: Option<NotFound>,
}

#[derive(Debug, Default, Deserialize)]
struct AnswerAdded {
    #[serde(flatten)]
    counts: Added,
    #[serde(default)]
    statuses: Vec<AnswerStatus>,
}

#[derive(Debug, Deserialize)]
struct AnswerStatus {
    #[serde(default)]
    response: Option<RewatchAnswer>,
}

#[derive(Debug, Default, Deserialize)]
struct RewatchAnswer {
    #[serde(default)]
    rewatch_id: Option<u64>,
    #[serde(default)]
    rewatch_status: Option<String>,
    #[serde(default)]
    simkl_type: Option<String>,
}

impl RewatchAnswer {
    /// By the status alone: a rewatch under way names its id also when it
    /// refused the update. `one_title`: the ids sent are of just one title.
    fn read(self, one_title: bool) -> Rewatched {
        match self.rewatch_status.as_deref() {
            Some("active" | "completed" | "closed") => {
                Rewatched::Saved(self.rewatch_id.filter(|_| one_title || self.simkl_type.as_deref().is_some_and(|t| t != "anime")))
            }
            Some("first_watch") => Rewatched::FirstWatch,
            Some("pro_required") => Rewatched::NeedsPro,
            Some("not_eligible") => Rewatched::Planned,
            Some("too_soon") => Rewatched::TooSoon,
            _ => Rewatched::Ignored,
        }
    }
}

impl User {
    /// Whether the account keeps rewatches. `None` when Simkl doesn't say
    /// which plan it is, or names one not known here.
    pub fn has_rewatches(&self) -> Option<bool> {
        match self.account_type.as_deref()? {
            "pro" | "vip" => Some(true),
            "free" => Some(false),
            _ => None,
        }
    }
}

impl Client {
    /// Adds a movie or episode that was watched again to a rewatch: the one
    /// with the id `rewatch`, or the one under way, or a new one. Without an
    /// id, an episode the one under way already has begins a new one: Simkl
    /// closes the other when the two watches are more than 48 hours apart.
    pub async fn mark_rewatched(&self, media: &MediaRef, rewatch: Option<u64>) -> Result<Rewatched> {
        let at = media.watched_time().unwrap_or_else(SystemTime::now);
        let mut body = history_body(media, &crate::iso8601(at))?;
        if let Some(id) = rewatch
            && let Some(lists) = body.as_object_mut()
        {
            for title in lists.values_mut().filter_map(|l| l.get_mut(0)) {
                title["rewatch_id"] = json!(id);
            }
        }
        let resp = self.send(Method::POST, "/sync/history", |r| r.query(&[("allow_rewatch", "yes")]).json(&body)).await?;
        let answer: Answer = resp.json().await?;
        if !answer.not_found.unwrap_or_default().is_empty() {
            return Ok(Rewatched::NotFound);
        }
        let AnswerAdded { counts, statuses } = answer.added.unwrap_or_default();
        let first = statuses.into_iter().find_map(|s| s.response).unwrap_or_default();
        let one_title = media.kind == MediaKind::Movie || media.ids.simkl.is_some();
        Ok(match first.read(one_title) {
            // A first watch goes on the history without a word about it.
            Rewatched::Ignored if counts.movies + counts.shows + counts.episodes > 0 => Rewatched::FirstWatch,
            other => other,
        })
    }
}
