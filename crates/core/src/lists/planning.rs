//! Add to Planning: puts a title that is on no list on the one of titles to
//! watch, now or when its service answers again, and an anime on both services
//! when one change is for both. MyAnimeList gets it beside AniList.

use std::sync::Arc;

use trackers::Ids;
use trackers::anilist::SaveOutcome;
use trackers::simkl::{Catalog, EntryEdit, ListName};

use super::editor::{CONNECT_SIMKL, find_on_simkl};
use super::{ANILIST_NOT_CONNECTED, Bucket, EntryId, SIMKL_NOT_CONNECTED, list_of, tracker_error};
use crate::list_entry::{Form, ListChange, PLANNING, form_of};
use crate::{match_fixes, my_list};
use crate::tracking::{self, Host, ListTitle, Seasons, Service, Services, SimklTitleRef, Went};

/// The same title on the other service.
pub enum Twin {
    Is(EntryId),
    /// It has none of its own for it.
    Missing,
    /// One change isn't for both: other titles than anime, or Settings.
    NotWanted,
}

/// The entry of `entry`'s anime on the other service. `known`: what is known
/// of it without asking.
pub async fn twin(entry: EntryId, known: Option<EntryId>, device: &str) -> Result<Twin, String> {
    if let Some(known) = known {
        return Ok(Twin::Is(known));
    }
    let client = tracking::simkl_client().ok_or(CONNECT_SIMKL);
    let found = match entry {
        EntryId::AniList(media_id) => find_on_simkl(&client?, media_id, device).await?,
        // Neither on a list nor opened yet: its page says.
        EntryId::Simkl(Catalog::Anime, id) => {
            let page = client?.title_page(Catalog::Anime, id).await.map_err(|e| tracker_error(Service::Simkl, &e, device))?;
            // The user's own match goes before what the page says.
            let is_movie = page.anime_type.as_deref() == Some("movie");
            if let Some(fixed) = match_fixes::with(|f| f.anilist_for_simkl(id, is_movie)) {
                return Ok(Twin::Is(EntryId::AniList(fixed)));
            }
            let anilist = tracking::anilist_client();
            let id = my_list::on_anilist(anilist.as_ref(), &page.ids).await.map_err(|e| tracker_error(Service::AniList, &e, device))?;
            id.map(EntryId::AniList)
        }
        EntryId::Simkl(..) => return Ok(Twin::NotWanted),
    };
    Ok(found.map_or(Twin::Missing, Twin::Is))
}

/// Adding a title that is on no list, as far as Kuragari knows.
fn to_planning() -> ListChange {
    let was = form_of(None);
    ListChange { now: Some(Form { status: PLANNING, ..was.clone() }), was, unread: true, at: store::unix_now() }
}

/// What came of Add to Planning.
pub struct Planned {
    /// The list it is on now.
    pub bucket: Bucket,
    /// It was on one already.
    pub already: bool,
    /// The service is down, so the change waits for it.
    pub later: bool,
}

/// Where Add to Planning put a title.
pub struct Added {
    pub entry: EntryId,
    pub on: Planned,
    /// The same anime on MyAnimeList, when `on` is AniList's. An error says
    /// why it isn't there.
    pub mal: Option<Result<Planned, String>>,
    pub other: Other,
}

/// The same anime on Simkl, or for one of Simkl's on AniList.
pub enum Other {
    Went(EntryId, Planned),
    /// Why it isn't there.
    Failed(String),
    /// That service has no entry of its own for it.
    Missing,
    /// It was to go to one service only.
    None,
}

/// Add to Planning, on all services when one change is for all. `twin`: the
/// same title on the other one, asked for once it is on this one.
pub async fn add(app: &Arc<impl Host>, entry: EntryId, title: &str, twin: impl Future<Output = Result<Twin, String>>, device: &str) -> Result<Added, String> {
    let on = save_plan(app, entry, title, device).await?;
    let mut mal = if on.already { None } else { besides(app, entry, title).await };
    let other = match twin.await {
        // It was on a list already, so nothing was added.
        _ if on.already => Other::None,
        Ok(Twin::NotWanted) => Other::None,
        Ok(Twin::Missing) => Other::Missing,
        Ok(Twin::Is(twin)) => match save_plan(app, twin, title, device).await {
            Ok(p) => {
                // Watched or on hold there, it isn't planned.
                if !p.already || p.bucket == Bucket::Planning {
                    mal = mal.or(besides(app, twin, title).await);
                }
                Other::Went(twin, p)
            }
            Err(e) => Other::Failed(e),
        },
        Err(e) => Other::Failed(e),
    };
    Ok(Added { entry, on, mal, other })
}

/// The anime `entry` on MyAnimeList too, when that is beside AniList.
async fn besides(app: &Arc<impl Host>, entry: EntryId, title: &str) -> Option<Result<Planned, String>> {
    let (id, s) = (entry.anilist()?, Service::MyAnimeList);
    if !tracking::mal_goes_along() {
        return None;
    }
    if tracking::waiting_anilist_change(app.store(), s, id).is_some_and(|c| c.now.is_some()) {
        return Some(Ok(Planned { bucket: Bucket::Planning, already: true, later: true }));
    }
    let went = tracking::change_now(app, s, id, title, to_planning()).await;
    Some(went.map(|w| Planned { bucket: Bucket::Planning, already: false, later: w == Went::Waits }))
}

impl Added {
    /// It was added wherever it should be, so the message only confirms it.
    pub fn is_plain(&self) -> bool {
        let other = match &self.other {
            Other::Went(_, p) => !p.later,
            Other::None => true,
            Other::Missing | Other::Failed(_) => false,
        };
        let mal = self.mal.as_ref().is_none_or(|m| m.as_ref().is_ok_and(|p| !p.later));
        other && mal && !self.on.later && !self.on.already
    }
}

/// What the toast says of it, and whether something went wrong.
pub fn plan_toast(title: &str, added: &Added) -> (String, bool) {
    let Added { entry, on, mal, other } = added;
    let service = entry.named_on();
    let list = on.bucket.name_on(service);
    if on.already {
        return (format!("{title} is already on your {list}"), false);
    }
    let there = match entry {
        EntryId::AniList(_) => Service::Simkl,
        EntryId::Simkl(..) => tracking::anime_service(),
    };
    // Every service with a part in it.
    let mut parts = vec![(service, on.later)];
    if let Some(Ok(p)) = mal
        && !p.already
    {
        parts.push((Service::MyAnimeList, p.later));
    }
    if let Other::Went(_, p) = other
        && !p.already
    {
        parts.push((there, p.later));
    }
    let on_all = |later: bool| Services::of(|s| parts.contains(&(s, later)));
    let (now, later) = (on_all(false), on_all(true));
    let (name, back) = (Bucket::Planning.name(), if later.several() { "they're" } else { "it's" });
    let away = format!("{} {} answering", later.names(), if later.several() { "aren't" } else { "isn't" });
    let mut refused: Vec<(Service, &str)> = Vec::new();
    if let Some(Err(why)) = mal {
        refused.push((Service::MyAnimeList, why));
    }
    if let Other::Failed(why) = other {
        refused.push((there, why));
    }
    let missing = matches!(other, Other::Missing);
    if !refused.is_empty() {
        let not = Services::of(|s| refused.iter().any(|(r, _)| *r == s)).names();
        let mut whys: Vec<&str> = refused.iter().map(|(_, why)| *why).collect();
        whys.dedup();
        let whys = whys.join(" ");
        let waits = if later.any() { format!(" {away}, so it goes there when {back} back.") } else { String::new() };
        let text = if now.any() {
            format!("Added {title} to {name} on {}, but not on {not}. {whys}{waits}", now.names())
        } else {
            format!("Couldn't add {title} to {name} on {not}. {whys}{waits}")
        };
        return (text, true);
    }
    let text = match (now.any(), later.any()) {
        (true, true) => format!("Added {title} to {name} on {}. {away}, so it goes there when {back} back.", now.names()),
        (true, false) if missing => format!("Added {title} to {name} on {} only. {} has no entry of its own for it.", now.names(), there.name()),
        (true, false) if now.several() => format!("Added {title} to {name} on {}", now.names()),
        (true, false) => format!("Added {title} to {list}"),
        (false, _) => format!("{away}. {title} goes to {} when {back} back.", if later.several() { name } else { list }),
    };
    (text, false)
}

/// Puts `entry` on the list of titles to watch, now or when its service
/// answers again.
async fn save_plan(app: &Arc<impl Host>, entry: EntryId, title: &str, device: &str) -> Result<Planned, String> {
    let waiting = match entry {
        EntryId::AniList(id) => tracking::waiting_anilist_change(app.store(), entry.named_on(), id),
        EntryId::Simkl(catalog, id) => tracking::waiting_simkl_change(app.store(), catalog, id),
    };
    if let Some(bucket) = waiting.as_ref().and_then(|c| list_of(c.now.as_ref()?)) {
        // A change that says more is on its way already.
        return Ok(Planned { bucket, already: true, later: true });
    }
    match send_plan(app, entry, device).await {
        Ok((bucket, already)) => Ok(Planned { bucket, already, later: false }),
        Err((e, Some(change))) => {
            log::info!("Add to Planning waits: {e}");
            tracking::change_later(app, change, title, to_planning())?;
            // One that was to be taken off stays where it is.
            let bucket = waiting.and_then(|c| list_of(&c.was)).unwrap_or(Bucket::Planning);
            Ok(Planned { bucket, already: false, later: true })
        }
        Err((e, None)) => Err(e),
    }
}

/// Why it didn't work, and which title to try again later if that may help.
type NotNow = (String, Option<ListTitle>);

async fn send_plan(app: &Arc<impl Host>, entry: EntryId, device: &str) -> Result<(Bucket, bool), NotNow> {
    match entry {
        EntryId::AniList(id) => {
            let on = entry.named_on();
            let client = tracking::anime_client(on).ok_or((ANILIST_NOT_CONNECTED.to_owned(), None))?;
            let outcome = client.add_to_planning(id).await.map_err(|e| (tracker_error(on, &e, device), e.is_retryable().then_some(ListTitle::anime(on, id))))?;
            tracking::drop_anilist_change(app, on, id);
            let (SaveOutcome::Updated(saved) | SaveOutcome::Unchanged(saved)) = &outcome;
            tracking::anilist_saved(on, saved);
            Ok((saved.status.map_or(Bucket::Planning, Bucket::of), matches!(outcome, SaveOutcome::Unchanged(_))))
        }
        EntryId::Simkl(catalog, id) => {
            let title = || {
                let title = SimklTitleRef { simkl: id, film: catalog == Catalog::Movie, seasons: Seasons::Unknown, ids: Ids::default() };
                ListTitle::Simkl { catalog, title }
            };
            let error = |e: trackers::Error| (tracker_error(Service::Simkl, &e, device), e.is_retryable().then(title));
            let client = tracking::simkl_client().ok_or((SIMKL_NOT_CONNECTED.to_owned(), None))?;
            // Watching an episode may have added it since the lists were read.
            if let Some(list) = client.progress(catalog, id).await.map_err(error)?.list {
                return Ok((list.into(), true));
            }
            // One waiting to take it off isn't wanted any more.
            tracking::drop_simkl_change(app, catalog, id);
            let mut edit = EntryEdit { list: Some(ListName::PlanToWatch), ..EntryEdit::default() };
            let list = client.save_entry(catalog, id, &mut edit).await.map_err(error)?;
            Ok((list.map_or(Bucket::Planning, Bucket::from), false))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toast_says_where_a_title_was_added() {
        let on = |already, later| Planned { bucket: Bucket::Planning, already, later };
        let said = |on, other| plan_toast("Frieren", &Added { entry: EntryId::AniList(1), on, mal: None, other });
        let went = |p| Other::Went(EntryId::Simkl(Catalog::Anime, 2), p);
        assert_eq!(said(on(false, false), went(on(false, false))).0, "Added Frieren to Planning on AniList and Simkl");
        assert_eq!(said(on(false, false), went(on(false, true))).0, "Added Frieren to Planning on AniList. Simkl isn't answering, so it goes there when it's back.");
        assert_eq!(said(on(false, false), went(on(true, false))).0, "Added Frieren to Planning");
        assert_eq!(said(on(false, false), Other::Failed("No.".into())), ("Added Frieren to Planning on AniList, but not on Simkl. No.".into(), true));
        assert_eq!(said(on(false, false), Other::Missing), ("Added Frieren to Planning on AniList only. Simkl has no entry of its own for it.".into(), false));
        assert_eq!(said(on(true, false), Other::None).0, "Frieren is already on your Planning");
        assert_eq!(said(on(false, true), Other::None).0, "AniList isn't answering. Frieren goes to Planning when it's back.");

        let three = |mal, other| plan_toast("Frieren", &Added { entry: EntryId::AniList(1), on: on(false, false), mal: Some(mal), other });
        assert_eq!(three(Ok(on(false, false)), went(on(false, false))).0, "Added Frieren to Planning on AniList, MyAnimeList and Simkl");
        assert_eq!(
            three(Ok(on(false, true)), went(on(false, true))).0,
            "Added Frieren to Planning on AniList. MyAnimeList and Simkl aren't answering, so it goes there when they're back."
        );
        assert_eq!(three(Err("No.".into()), Other::None), ("Added Frieren to Planning on AniList, but not on MyAnimeList. No.".into(), true));
        assert_eq!(
            three(Err("No.".into()), Other::Failed("Never.".into())),
            ("Added Frieren to Planning on AniList, but not on MyAnimeList and Simkl. No. Never.".into(), true)
        );
        assert_eq!(
            three(Err("No.".into()), went(on(false, true))),
            ("Added Frieren to Planning on AniList, but not on MyAnimeList. No. Simkl isn't answering, so it goes there when it's back.".into(), true)
        );
        assert_eq!(
            said(on(false, true), Other::Failed("No.".into())),
            ("Couldn't add Frieren to Planning on Simkl. No. AniList isn't answering, so it goes there when it's back.".into(), true)
        );

        let plain = |on, other| Added { entry: EntryId::AniList(1), on, mal: None, other }.is_plain();
        assert!(plain(on(false, false), Other::None) && plain(on(false, false), went(on(false, false))) && plain(on(false, false), went(on(true, false))));
        for (first, other) in [
            (on(true, false), Other::None),
            (on(false, true), Other::None),
            (on(false, false), went(on(false, true))),
            (on(true, false), went(on(false, false))),
            (on(false, false), Other::Missing),
            (on(false, false), Other::Failed("No.".into())),
        ] {
            assert!(!plain(first, other), "there is more to say than that it was added");
        }
    }
}
