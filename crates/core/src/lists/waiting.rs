//! Changes to the lists that still wait for their service.

use trackers::anilist::ListStatus;

use super::{Bucket, EntryId, Kind, Row};
use crate::list_entry::{COMPLETED, DROPPED, Form, ListChange, PAUSED, PLANNING, REWATCHING, STATUSES, WATCHING, form_of, parse_count};
use crate::tracking::ListTitle;

/// A row as the list editor's form, with what the lists don't say left out.
pub fn last_form(r: &Row) -> Form {
    let status = match r.bucket {
        _ if r.rewatching => REWATCHING,
        Bucket::Watching => WATCHING,
        Bucket::Planning => PLANNING,
        Bucket::Completed => COMPLETED,
        Bucket::Paused => PAUSED,
        Bucket::Dropped => DROPPED,
    };
    Form { status, score: r.score.unwrap_or(0) as i32, progress: r.progress.to_string(), ..form_of(None) }
}

/// The status and episodes a form stands for, `None` on no list.
pub fn standing_of(f: &Form) -> Option<(ListStatus, u32)> {
    let status = usize::try_from(f.status).ok().and_then(|i| STATUSES.get(i).copied())?;
    Some((status, parse_count(&f.progress).unwrap_or(0)))
}

/// The list a form stands for.
pub fn list_of(f: &Form) -> Option<Bucket> {
    standing_of(f).map(|(status, _)| Bucket::of(status))
}

pub fn score_of(f: &Form) -> Option<u8> {
    u8::try_from(f.score).ok().filter(|s| *s > 0)
}

impl EntryId {
    /// The entry a change that waits is for.
    pub fn of(title: &ListTitle) -> EntryId {
        match title {
            ListTitle::AniList(id) | ListTitle::MyAnimeList(id) => EntryId::AniList(*id),
            ListTitle::Simkl { catalog, title } => EntryId::Simkl(*catalog, title.simkl),
        }
    }
}

/// Puts the changes that wait on top of lists that were just read.
pub fn put_waiting(rows: &mut Vec<Row>, waiting: Vec<(ListTitle, ListChange)>) {
    for (title, change) in waiting {
        let entry = EntryId::of(&title);
        if change.now.is_none() {
            rows.retain(|r| !r.entry.same(entry));
            continue;
        }
        for r in rows.iter_mut().filter(|r| r.entry.same(entry)) {
            let Some(to) = change.onto(&last_form(r)) else { continue };
            let Some((status, progress)) = standing_of(&to) else { continue };
            r.bucket = Bucket::of(status);
            r.rewatching = status == ListStatus::Repeating;
            if r.kind != Kind::Movie {
                r.progress = progress;
            }
            r.score = score_of(&to).map(u32::from);
        }
    }
}
